use super::{desktop_host, to_wide};
use crate::model::drag::{DragDecision, drag_decision};
use std::{cell::Cell, path::PathBuf, rc::Rc};
use windows::{
    Win32::{
        Foundation::{
            DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, POINT, S_OK,
        },
        System::{
            Com::IDataObject,
            Ole::*,
            SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
        },
        UI::Shell::{
            BHID_DataObject, Common::ITEMIDLIST, ILFree, SHCreateShellItemArrayFromIDLists,
            SHParseDisplayName,
        },
        UI::WindowsAndMessaging::GetCursorPos,
    },
    core::{BOOL, HRESULT, PCWSTR},
};

#[windows_core::implement(IDropSource)]
struct DropSource {
    desktop: Rc<Cell<Option<POINT>>>,
}

impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, escape_pressed: BOOL, key_state: MODIFIERKEYS_FLAGS) -> HRESULT {
        match drag_decision(escape_pressed.as_bool(), key_state.contains(MK_LBUTTON)) {
            DragDecision::Continue => S_OK,
            DragDecision::Drop => {
                // 在 Explorer 接收文件前截获空白桌面落点，避免复制或移动真实文件。
                let mut pt = POINT::default();
                // SAFETY: 输出指针指向本次回调中的有效坐标。
                if unsafe { GetCursorPos(&mut pt) }.is_ok()
                    && desktop_host::is_point_on_empty_desktop(pt.x, pt.y)
                {
                    self.desktop.set(Some(pt));
                    return DRAGDROP_S_CANCEL;
                }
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

/// 仅空白桌面返回松手坐标。其它落点交给 OLE，取消时不触发桌面操作。
pub fn start_file_drag(paths: &[PathBuf]) -> Result<Option<POINT>, DragError> {
    let data_object = file_data(paths).ok_or(DragError::Setup)?;
    let desktop = Rc::new(Cell::new(None));
    let drop_source: IDropSource = DropSource {
        desktop: desktop.clone(),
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
    if status == DRAGDROP_S_CANCEL && desktop.get().is_none() {
        return Err(DragError::Cancelled);
    }
    Ok(desktop.get())
}
