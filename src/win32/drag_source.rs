use super::to_wide;
use crate::model::drag::{DragDecision, drag_decision};
use std::{cell::Cell, path::PathBuf, rc::Rc};
use windows::{
    Win32::{
        Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK},
        System::{
            Com::IDataObject,
            Ole::*,
            SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
        },
        UI::Shell::{
            BHID_DataObject, Common::ITEMIDLIST, ILFree, SHCreateShellItemArrayFromIDLists,
            SHParseDisplayName,
        },
    },
    core::{BOOL, HRESULT, PCWSTR},
};

#[windows_core::implement(IDropSource)]
struct DropSource {
    released: Rc<Cell<bool>>,
}

impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, escape_pressed: BOOL, key_state: MODIFIERKEYS_FLAGS) -> HRESULT {
        match drag_decision(escape_pressed.as_bool(), key_state.contains(MK_LBUTTON)) {
            DragDecision::Continue => S_OK,
            DragDecision::Drop => {
                self.released.set(true);
                DRAGDROP_S_DROP
            }
            DragDecision::Cancel => DRAGDROP_S_CANCEL,
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

struct Pidls(Vec<*const ITEMIDLIST>);

impl Drop for Pidls {
    fn drop(&mut self) {
        for &pidl in &self.0 {
            // SAFETY: 每个非空 PIDL 均由 Shell 独立分配，只有此守卫负责释放。
            unsafe { ILFree(Some(pidl)) };
        }
    }
}

fn file_data(paths: &[PathBuf]) -> Option<IDataObject> {
    let mut pidls = Pidls(Vec::with_capacity(paths.len()));
    for path in paths.iter().filter(|p| p.exists()) {
        let wide = to_wide(path);
        let mut pidl = std::ptr::null_mut();
        // SAFETY: 路径以零结尾，输出指针有效，返回的分配立即交给守卫。
        let result = unsafe { SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None) };
        if pidl.is_null() {
            return None;
        }
        pidls.0.push(pidl);
        result.ok()?;
    }
    if pidls.0.is_empty() {
        return None;
    }
    // SAFETY: 守卫保持所有绝对 PIDL 有效，Shell 数组提供标准数据对象接口。
    let data_object = unsafe {
        let array = SHCreateShellItemArrayFromIDLists(&pidls.0).ok()?;
        array
            .BindToHandler::<_, IDataObject>(None, &BHID_DataObject)
            .ok()?
    };
    Some(data_object)
}

pub enum DragError {
    Setup,
    Cancelled,
    Ole(HRESULT),
}

/// 仅在松开鼠标且没有目标接收时返回 Ok(None)，取消和初始化失败不触发桌面操作。
pub fn start_file_drag(paths: &[PathBuf]) -> Result<Option<DROPEFFECT>, DragError> {
    let data_object = file_data(paths).ok_or(DragError::Setup)?;
    let released = Rc::new(Cell::new(false));
    let drop_source: IDropSource = DropSource {
        released: released.clone(),
    }
    .into();
    let mut effect = DROPEFFECT_NONE;
    // SAFETY: OLE STA 上两个接口和输出参数在整个嵌套消息循环期间有效。
    let status = unsafe {
        DoDragDrop(
            &data_object,
            &drop_source,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
            &mut effect,
        )
    };
    if status != DRAGDROP_S_DROP && status != DRAGDROP_S_CANCEL {
        return Err(DragError::Ole(status));
    }
    if !released.get() {
        return Err(DragError::Cancelled);
    }
    Ok((status == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE).then_some(effect))
}
