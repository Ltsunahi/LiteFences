//! 版本比较只看三个数字，快捷键使用 Win32 虚拟键码，便于跨平台测试。
pub fn parse_semver(tag: &str) -> Option<(u32, u32, u32)> {
    let tag = tag.trim();
    let core = tag
        .strip_prefix(['v', 'V'])
        .unwrap_or(tag)
        .split(['-', '+'])
        .next()?;
    let mut parts = core.split('.');
    let mut number = || {
        let s = parts.next()?;
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    };
    let version = (number()?, number()?, number()?);
    parts.next().is_none().then_some(version)
}

pub fn is_newer_version(current: &str, latest_tag: &str) -> bool {
    matches!((parse_semver(current), parse_semver(latest_tag)), (Some(a), Some(b)) if b > a)
}

pub fn is_valid_hotkey(modifiers: u32, vk: u32) -> bool {
    modifiers & 15 != 0
        && (1..=0xfe).contains(&vk)
        && !matches!(vk, 0x10..=0x12 | 0x5b | 0x5c | 0xa0..=0xa5)
}

pub fn format_hotkey(modifiers: u32, vk: u32) -> String {
    let mut text = String::new();
    for (mask, label) in [(2, "Ctrl+"), (1, "Alt+"), (4, "Shift+"), (8, "Win+")] {
        if modifiers & mask != 0 {
            text.push_str(label);
        }
    }
    let key = match vk {
        8 => "Backspace",
        9 => "Tab",
        13 => "Enter",
        19 => "Pause",
        20 => "Caps Lock",
        27 => "Esc",
        32 => "Space",
        33 => "Page Up",
        34 => "Page Down",
        35 => "End",
        36 => "Home",
        37 => "Left",
        38 => "Up",
        39 => "Right",
        40 => "Down",
        44 => "Print Screen",
        45 => "Insert",
        46 => "Delete",
        0x30..=0x39 | 0x41..=0x5a => return format!("{text}{}", vk as u8 as char),
        0x60..=0x69 => return format!("{text}Num{}", vk - 0x60),
        0x70..=0x87 => return format!("{text}F{}", vk - 0x6f),
        0xba => ";",
        0xbb => "=",
        0xbc => ",",
        0xbd => "-",
        0xbe => ".",
        0xbf => "/",
        _ => return format!("{text}VK 0x{vk:02X}"),
    };
    text.push_str(key);
    text
}

#[derive(serde::Deserialize)]
pub struct Release {
    pub tag_name: String,
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

#[derive(serde::Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
}

impl Release {
    pub fn msi_download_url(&self) -> Option<&str> {
        self.assets
            .iter()
            .find(|asset| {
                asset.name.to_ascii_lowercase().ends_with(".msi")
                    && asset.browser_download_url.starts_with("https://")
            })
            .map(|asset| asset.browser_download_url.as_str())
    }
}

pub fn installer_filename(tag: &str) -> Option<String> {
    let (major, minor, patch) = parse_semver(tag)?;
    Some(format!("LiteFences-update-{major}.{minor}.{patch}.msi"))
}

pub fn safe_upgrade_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['"', '&', '|', '%', '!', '^', '<', '>'])
        && !path.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_tags() {
        for tag in ["1.20.3", " v1.20.3 ", "V1.20.3-rc.1+build.7", "1.20.3+sha"] {
            assert_eq!(parse_semver(tag), Some((1, 20, 3)));
        }
        for tag in [
            "",
            "v",
            "vv1.2.3",
            "1.2",
            "1.2.3.4",
            "1..3",
            "1.2.x",
            "1.2.3beta",
            "4294967296.0.0",
        ] {
            assert_eq!(parse_semver(tag), None, "{tag}");
        }
    }

    #[test]
    fn comparison_is_numeric_and_strict() {
        for newer in ["v2.0.0", "V1.10.0", "1.9.10-rc.1"] {
            assert!(is_newer_version("1.9.9", newer));
            assert!(!is_newer_version(newer, "1.9.9"));
        }
        assert!(!is_newer_version("1.2.3-alpha", "v1.2.3+build"));
        assert!(!is_newer_version("bad", "1.0.0"));
        assert!(!is_newer_version("1.0.0", "bad"));
    }

    #[test]
    fn hotkey_names() {
        for (mods, key, name) in [
            (3, 32, "Ctrl+Alt+Space"),
            (15, 65, "Ctrl+Alt+Shift+Win+A"),
            (8, 90, "Win+Z"),
            (4, 48, "Shift+0"),
            (1, 57, "Alt+9"),
            (2, 112, "Ctrl+F1"),
            (0, 123, "F12"),
            (0x4002, 46, "Ctrl+Delete"),
            (1, 0xfe, "Alt+VK 0xFE"),
        ] {
            assert_eq!(format_hotkey(mods, key), name);
        }
    }

    #[test]
    fn requires_modifier_and_primary() {
        for mods in [1, 2, 4, 8, 15, 0x4003] {
            assert!(is_valid_hotkey(mods, 32));
        }
        for mods in [0, 16, 0x4000] {
            assert!(!is_valid_hotkey(mods, 65));
        }
        for key in [
            0, 16, 17, 18, 91, 92, 160, 161, 162, 163, 164, 165, 255, 256,
        ] {
            assert!(!is_valid_hotkey(3, key));
        }
    }
    #[test]
    fn selects_first_https_msi() -> serde_json::Result<()> {
        let mut release: Release =
            serde_json::from_str(r#"{"tag_name":"v2.0.0","html_url":"https://github.com/"}"#)?;
        assert_eq!(release.msi_download_url(), None);
        release.assets = serde_json::from_str(
            r#"[
            {"name":"a.msi.zip","browser_download_url":"https://example.com/zip"},
            {"name":"a.msi","browser_download_url":"http://example.com/plain"},
            {"name":"b.MsI","browser_download_url":"https://example.com/first"},
            {"name":"c.msi","browser_download_url":"https://example.com/second"}
        ]"#,
        )?;
        assert_eq!(
            release.msi_download_url(),
            Some("https://example.com/first")
        );
        Ok(())
    }

    #[test]
    fn installer_uses_only_numeric_version() {
        assert_eq!(
            installer_filename("v1.02.3-../../evil&cmd").as_deref(),
            Some("LiteFences-update-1.2.3.msi")
        );
        assert_eq!(installer_filename("../bad"), None);
    }

    #[test]
    fn upgrade_paths_reject_shell_syntax() {
        assert!(safe_upgrade_path(r"C:\用户\App Files (x64)\litefences.exe"));
        for path in [
            "", "a\"b", "a&b", "a|b", "a\rb", "a\nb", "%TEMP%", "!x!", "a^b", "a>b", "a\0b",
        ] {
            assert!(!safe_upgrade_path(path));
        }
    }
}
