use std::{cell::Cell, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Ole::*, SystemServices::MODIFIERKEYS_FLAGS},
        UI::Shell::{DragQueryFileW, HDROP},
    },
    core::{Ref, Result},
};

#[windows_core::implement(IDropTarget)]
struct Target {
    supported: Cell<bool>,
    on_hover: Box<dyn Fn(bool)>,
    on_drop: Box<dyn Fn(Vec<PathBuf>)>,
}

fn format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

fn paths(data: &IDataObject) -> Result<Vec<PathBuf>> {
    // SAFETY: 只按请求的 HGLOBAL 格式读取，所有路径均在释放介质前复制。
    unsafe {
        let mut medium = data.GetData(&format())?;
        let mut files = Vec::new();
        if medium.tymed == TYMED_HGLOBAL.0 as u32 && !medium.u.hGlobal.is_invalid() {
            let h = HDROP(medium.u.hGlobal.0);
            for index in 0..DragQueryFileW(h, u32::MAX, None) {
                let len = DragQueryFileW(h, index, None);
                if len == 0 || len >= 32768 {
                    continue;
                }
                let mut buf = vec![0; len as usize + 1];
                if DragQueryFileW(h, index, Some(&mut buf)) == len {
                    files.push(OsString::from_wide(&buf[..len as usize]).into());
                }
            }
        }
        ReleaseStgMedium(&mut medium);
        Ok(files)
    }
}

fn negotiate(ptr: *mut DROPEFFECT, supported: bool) -> Result<bool> {
    // SAFETY: OLE 在回调期间提供可写的输入输出参数。
    let effect = unsafe { ptr.as_mut() }.ok_or(E_POINTER)?;
    *effect = if supported && effect.contains(DROPEFFECT_LINK) {
        DROPEFFECT_LINK
    } else if supported && effect.contains(DROPEFFECT_COPY) {
        DROPEFFECT_COPY
    } else {
        DROPEFFECT_NONE
    };
    Ok(*effect != DROPEFFECT_NONE)
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        e: *mut DROPEFFECT,
    ) -> Result<()> {
        // SAFETY: 格式描述在同步查询期间有效。
        self.supported.set(
            data.as_ref()
                .is_some_and(|d| unsafe { d.QueryGetData(&format()).is_ok() }),
        );
        (self.on_hover)(negotiate(e, self.supported.get())?);
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        (self.on_hover)(negotiate(e, self.supported.get())?);
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.supported.set(false);
        (self.on_hover)(false);
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        e: *mut DROPEFFECT,
    ) -> Result<()> {
        let allowed = self.supported.get();
        self.DragLeave()?;
        if negotiate(e, allowed)? {
            let files = data
                .as_ref()
                .and_then(|d| paths(d).ok())
                .unwrap_or_default();
            if files.is_empty() {
                negotiate(e, false)?;
            } else {
                (self.on_drop)(files);
            }
        }
        Ok(())
    }
}

/// 在窗口所属的 OLE STA 线程注册，并在销毁前于同一线程撤销。
pub fn register_drop_target(
    hwnd: HWND,
    on_hover: Box<dyn Fn(bool)>,
    on_drop: Box<dyn Fn(Vec<PathBuf>)>,
) -> Result<()> {
    let target: IDropTarget = Target {
        supported: Cell::new(false),
        on_hover,
        on_drop,
    }
    .into();
    // SAFETY: 成功时 OLE 持有自己的接口引用。
    unsafe { RegisterDragDrop(hwnd, &target) }
}
pub fn revoke_drop_target(hwnd: HWND) -> Result<()> {
    // SAFETY: 由窗口线程配对撤销注册。
    unsafe { RevokeDragDrop(hwnd) }
}

#[test]
fn only_reference_effects_are_returned() {
    for (mut offered, supported, expected) in [
        (DROPEFFECT_MOVE, true, DROPEFFECT_NONE),
        (DROPEFFECT_COPY | DROPEFFECT_MOVE, true, DROPEFFECT_COPY),
        (
            DROPEFFECT_LINK | DROPEFFECT_COPY | DROPEFFECT_MOVE,
            true,
            DROPEFFECT_LINK,
        ),
        (DROPEFFECT_LINK, false, DROPEFFECT_NONE),
    ] {
        assert_eq!(
            negotiate(&mut offered, supported).unwrap(),
            expected != DROPEFFECT_NONE
        );
        assert_eq!(offered, expected);
    }
}
