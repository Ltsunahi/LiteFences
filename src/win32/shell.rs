use super::{to_wide, with_com};
use crate::model::{
    icon_cache::{ICON_BYTES, ICON_SIZE},
    icon_pixels::{
        is_corner_icon, is_framed_small_icon, needs_premultiply, resample_bgra_premultiplied,
    },
    shell_paths::path_list,
};
use std::{
    collections::HashSet,
    ffi::OsString,
    fs,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::MetadataExt,
    },
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use windows::{
    Win32::{
        Foundation::{HWND, SIZE},
        Graphics::Gdi::*,
        Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM},
        System::Com::CoTaskMemFree,
        UI::{
            Controls::{IImageList, ILD_TRANSPARENT},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{GUID, PCWSTR, w},
};

#[derive(Debug, Clone)]
pub struct ShellEntry {
    pub path: PathBuf,
    pub display_name: String,
    pub is_dir: bool,
    pub modified_unix: u64,
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: 成功时 Shell 返回以零结尾的路径，复制后按 COM 约定释放。
    unsafe {
        let ptr = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = OsString::from_wide(ptr.as_wide());
        CoTaskMemFree(Some(ptr.0.cast()));
        Some(path.into())
    }
}

fn file_operation(
    owner: HWND,
    paths: &[PathBuf],
    action: u32,
    flags: FILEOPERATION_FLAGS,
    dest: Option<&Path>,
) -> bool {
    let existing = paths.iter().filter(|p| p.is_absolute() && p.exists());
    let Some(from) = path_list(existing.map(|p| p.as_os_str().encode_wide())) else {
        return false;
    };
    let to = match dest {
        Some(dir) => {
            let Some(buf) = path_list([dir.as_os_str().encode_wide()]) else {
                return false;
            };
            Some(buf)
        }
        None => None,
    };
    let mut op = SHFILEOPSTRUCTW {
        hwnd: owner,
        wFunc: action,
        pFrom: PCWSTR(from.as_ptr()),
        pTo: to
            .as_ref()
            .map_or(PCWSTR::null(), |buf| PCWSTR(buf.as_ptr())),
        fFlags: flags.0 as u16,
        ..Default::default()
    };
    // SAFETY: 两个路径列表均以双零结束，缓冲区和输出结构在同步调用期间有效。
    let res = unsafe { SHFileOperationW(&mut op) };
    res == 0 && !op.fAnyOperationsAborted.as_bool()
}

pub fn delete_to_recycle_bin(owner: HWND, paths: &[PathBuf], permanent: bool) -> bool {
    let flags = if permanent {
        FOF_WANTNUKEWARNING
    } else {
        FOF_ALLOWUNDO | FOF_WANTNUKEWARNING
    };
    file_operation(owner, paths, FO_DELETE, flags, None)
}

pub fn copy_files_to_desktop(owner: HWND, paths: &[PathBuf]) -> bool {
    let Some(dir) = known_folder(&FOLDERID_Desktop) else {
        return false;
    };
    file_operation(
        owner,
        paths,
        FO_COPY,
        FOF_ALLOWUNDO | FOF_RENAMEONCOLLISION,
        Some(&dir),
    )
}

pub(super) fn desktop_dirs() -> impl Iterator<Item = PathBuf> {
    [FOLDERID_Desktop, FOLDERID_PublicDesktop]
        .into_iter()
        .filter_map(|id| known_folder(&id))
}

pub fn enumerate_desktop_entries() -> Vec<ShellEntry> {
    let mut seen = HashSet::new();
    desktop_dirs()
        .flat_map(|dir| enumerate_folder_entries(&dir, usize::MAX))
        .filter(|entry| seen.insert(entry.path.to_string_lossy().to_lowercase()))
        .collect()
}

pub fn enumerate_folder_entries(dir: &Path, max_items: usize) -> Vec<ShellEntry> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let meta = entry.metadata().ok()?;
            let path = entry.path();
            if meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0
                || entry.file_name().eq_ignore_ascii_case("desktop.ini")
            {
                return None;
            }
            let is_dir = meta.is_dir();
            let name = if !is_dir
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
            {
                path.file_stem()?
            } else {
                path.file_name()?
            };
            let modified_unix = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            Some(ShellEntry {
                display_name: name.to_string_lossy().into_owned(),
                path,
                is_dir,
                modified_unix,
            })
        })
        .take(max_items)
        .collect();
    entries.sort_by_cached_key(|e| (!e.is_dir, e.display_name.to_lowercase()));
    entries
}

#[derive(Debug, Clone)]
pub struct IconPixels {
    pub width: u32,
    pub height: u32,
    pub bgra_premultiplied: Vec<u8>,
}

fn read_bitmap(bitmap: HBITMAP) -> Option<(usize, usize, Vec<u8>)> {
    let mut bm = BITMAP::default();
    let size = size_of::<BITMAP>() as i32;
    // SAFETY: 输出缓冲区与 BITMAP 大小一致。
    if unsafe { GetObjectW(bitmap.into(), size, Some((&raw mut bm).cast())) } != size {
        return None;
    }
    let (width, height) = (bm.bmWidth, bm.bmHeight);
    if !(1..=1024).contains(&width) || !(1..=2048).contains(&height) {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    // SAFETY: 32 位 DIB 每行正好 width*4 字节，位图未选入 DC，读完立即释放屏幕 DC。
    unsafe {
        let dc = GetDC(None);
        if dc.is_invalid() {
            return None;
        }
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        if lines != height {
            return None;
        }
    }
    if bm.bmBitsPixel != 32 {
        for p in pixels.as_chunks_mut::<4>().0 {
            p[3] = 0
        }
    }
    Some((width as usize, height as usize, pixels))
}

fn decode_icon(info: &ICONINFO) -> Option<IconPixels> {
    let (width, height, mut pixels) = if info.hbmColor.is_invalid() {
        // 单色图标的上半部分为 AND 掩码，下半部分为 XOR 图像。
        let (w, h, mut mask) = read_bitmap(info.hbmMask)?;
        if h % 2 != 0 {
            return None;
        }
        let mut image = mask.split_off(mask.len() / 2);
        apply_mask(&mut image, &mask);
        (w, h / 2, image)
    } else {
        let (w, h, mut image) = read_bitmap(info.hbmColor)?;
        if !image.as_chunks::<4>().0.iter().any(|p| p[3] != 0) {
            let (mw, mh, mask) = read_bitmap(info.hbmMask)?;
            if (mw, mh) != (w, h) {
                return None;
            }
            apply_mask(&mut image, &mask);
        }
        (w, h, image)
    };
    premultiply(&mut pixels);
    normalize_icon(width, height, pixels)
}

fn normalize_icon(width: usize, height: usize, mut pixels: Vec<u8>) -> Option<IconPixels> {
    // 没有有效透明度的工厂位图交由带掩码的 HICON 路径处理。
    if !pixels.as_chunks::<4>().0.iter().any(|[_, _, _, a]| *a != 0)
        || is_corner_icon(&pixels, width, height)
        || is_framed_small_icon(&pixels, width, height)
    {
        return None;
    }
    let size = ICON_SIZE as usize;
    if (width, height) != (size, size) {
        pixels = resample_bgra_premultiplied(&pixels, width, height, size, size);
    }
    (pixels.len() == ICON_BYTES).then_some(IconPixels {
        width: ICON_SIZE,
        height: ICON_SIZE,
        bgra_premultiplied: pixels,
    })
}

fn apply_mask(image: &mut [u8], mask: &[u8]) {
    for (pixel, and) in image
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(mask.as_chunks::<4>().0)
    {
        pixel[3] = if and[0] == 0 { 255 } else { 0 };
    }
}

fn premultiply(image: &mut [u8]) {
    for pixel in image.as_chunks_mut::<4>().0 {
        let alpha = pixel[3] as u16;
        for channel in pixel.iter_mut().take(3) {
            *channel = ((*channel as u16 * alpha + 127) / 255) as u8;
        }
    }
}

fn factory_icon(path: &[u16]) -> Option<IconPixels> {
    if path.last() != Some(&0) {
        return None;
    }
    let size = SIZE { cx: 256, cy: 256 };
    // SAFETY: 调用方在 COM 作用域内传入零结尾路径，取得的位图由本函数释放。
    let bitmap = unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).ok()?;
        factory
            .GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
            .or_else(|_| factory.GetImage(size, SIIGBF_ICONONLY))
            .ok()?
    };
    let decoded = read_bitmap(bitmap);
    // SAFETY: GetImage 返回独占位图，读取结束后无论成功与否都释放。
    unsafe {
        let _ = DeleteObject(bitmap.into());
    }
    let (width, height, mut pixels) = decoded?;
    if needs_premultiply(&pixels) {
        premultiply(&mut pixels);
    }
    normalize_icon(width, height, pixels)
}

pub fn extract_icon_pixels(path: &Path) -> Option<IconPixels> {
    let path = to_wide(path);
    with_com(|| {
        if let Some(icon) = factory_icon(&path) {
            return Some(icon);
        }
        let mut file = SHFILEINFOW::default();
        // SAFETY: 路径以零结尾，输出缓冲区与 SHFILEINFOW 大小一致。
        if unsafe {
            SHGetFileInfoW(
                PCWSTR(path.as_ptr()),
                Default::default(),
                Some(&mut file),
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_SYSICONINDEX,
            )
        } == 0
        {
            return None;
        }
        [SHIL_JUMBO, SHIL_EXTRALARGE].into_iter().find_map(|kind| {
            // SAFETY: 索引来自系统图像列表，独立图标句柄交由解码函数释放。
            let icon = unsafe {
                let list: IImageList = SHGetImageList(kind as i32).ok()?;
                list.GetIcon(file.iIcon, ILD_TRANSPARENT.0).ok()?
            };
            decode_owned_icon(icon)
        })
    })
}

pub fn extract_ico_file_pixels(ico_path: &Path) -> Option<IconPixels> {
    let path = to_wide(ico_path);
    // SAFETY: 路径以零结尾，未使用共享标志，句柄交给解码函数释放。
    let handle = unsafe {
        LoadImageW(
            None,
            PCWSTR(path.as_ptr()),
            IMAGE_ICON,
            ICON_SIZE as i32,
            ICON_SIZE as i32,
            LR_LOADFROMFILE,
        )
    }
    .ok()?;
    decode_owned_icon(HICON(handle.0))
}
fn decode_owned_icon(icon: HICON) -> Option<IconPixels> {
    let mut info = ICONINFO::default();
    // SAFETY: 独占图标句柄，无论位图提取是否成功都释放。
    unsafe {
        let result = GetIconInfo(icon, &mut info);
        let _ = DestroyIcon(icon);
        result.ok()?;
    }
    let result = decode_icon(&info);
    for bitmap in [info.hbmColor, info.hbmMask] {
        if !bitmap.is_invalid() {
            // SAFETY: GetIconInfo 返回的位图归调用者所有，解码结束后分别释放。
            unsafe {
                let _ = DeleteObject(bitmap.into());
            }
        }
    }
    result
}

fn execute(path: &Path, verb: PCWSTR) -> bool {
    let path = to_wide(path);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: verb,
        lpFile: PCWSTR(path.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: 动词和路径在同步 Shell 调用结束前有效。
    with_com(|| unsafe { ShellExecuteExW(&mut info).is_ok() })
}
pub fn open_url(url: &str) -> bool {
    url.starts_with("https://github.com/Ltsunahi/LiteFences/releases/")
        && !url.contains(char::is_control)
        && execute(Path::new(url), w!("open"))
}
pub fn open_item(path: &Path) -> bool {
    execute(path, PCWSTR::null())
}
pub fn run_as_admin(path: &Path) -> bool {
    execute(path, w!("runas"))
}
pub fn show_properties(path: &Path) -> bool {
    let path = to_wide(path);
    // SAFETY: 以零结尾的文件路径在调用期间有效。
    with_com(|| unsafe {
        SHObjectProperties(None, SHOP_FILEPATH, PCWSTR(path.as_ptr()), PCWSTR::null()).as_bool()
    })
}
pub fn reveal_in_explorer(path: &Path) -> bool {
    let path = to_wide(path);
    // SAFETY: 不提供子项时 Shell 在父目录中选中绝对 PIDL，调用后释放 PIDL。
    with_com(|| unsafe {
        let mut id = std::ptr::null_mut();
        if SHParseDisplayName(PCWSTR(path.as_ptr()), None, &mut id, 0, None).is_err() {
            return false;
        }
        let result = SHOpenFolderAndSelectItems(id, None, 0).is_ok();
        CoTaskMemFree(Some(id.cast()));
        result
    })
}

pub fn copy_paths_to_clipboard(paths: &[PathBuf]) -> bool {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
        UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
    };
    if paths.is_empty() {
        return false;
    }
    let mut text = Vec::new();
    for path in paths {
        if !text.is_empty() {
            text.extend([13, 10]);
        }
        text.extend(path.as_os_str().encode_wide());
    }
    text.push(0);
    // SAFETY: 临时消息窗口作为剪贴板所有者，内存按 UTF-16 字节数分配，成功提交后归系统所有。
    unsafe {
        let owner = CreateWindowExW(
            0,
            w!("STATIC").0,
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            null_mut(),
            null(),
        );
        if owner.is_null() {
            return false;
        }
        let mem = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        let mut copied = false;
        if !mem.is_null() {
            let ptr = GlobalLock(mem).cast::<u16>();
            if !ptr.is_null() {
                ptr.copy_from_nonoverlapping(text.as_ptr(), text.len());
                GlobalUnlock(mem);
                if OpenClipboard(owner) != 0 {
                    copied = EmptyClipboard() != 0
                        && !SetClipboardData(CF_UNICODETEXT as u32, mem).is_null();
                    CloseClipboard();
                }
            }
            if !copied {
                GlobalFree(mem);
            }
        }
        DestroyWindow(owner);
        copied
    }
}

#[test]
fn alpha_is_rounded_and_transparent_rgb_is_cleared() {
    let mut pixels = [255, 128, 1, 128, 255, 255, 255, 0];
    premultiply(&mut pixels);
    assert_eq!(pixels, [128, 64, 1, 128, 0, 0, 0, 0]);
}

#[test]
fn white_mask_makes_pixel_transparent() {
    let mut pixels = [11, 22, 33, 0, 44, 55, 66, 0];
    apply_mask(&mut pixels, &[0, 0, 0, 0, 255, 255, 255, 0]);
    premultiply(&mut pixels);
    assert_eq!(pixels, [11, 22, 33, 255, 0, 0, 0, 0]);
}
