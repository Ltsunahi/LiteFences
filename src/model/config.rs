use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
/// 当前配置格式版本。加字段不用改它；只有不兼容改动才加 1。
pub const CONFIG_VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub settings: SettingsSection,
    /// 面板顺序 + 显示名 + 自定义图标（顺序即面板顺序）。
    pub items: Vec<ItemEntry>,
    /// 分组与组内路径（入口组不在这里，见 portals）。
    pub groups: Vec<GroupEntry>,
    pub portals: Vec<PortalEntry>,
    /// 手动添加的图标。
    pub custom: Vec<String>,
    /// 从面板移除、不再显示的桌面图标。
    pub hidden: Vec<String>,
    /// 首次使用引导是否已经看过。
    pub onboarded: bool,
    /// 各项目启动频次与最近启动时间（用于搜索同分排序加权）。
    pub usage: std::collections::BTreeMap<String, UsageEntry>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UsageEntry {
    #[serde(default)]
    pub count: u32,
    #[serde(default)]
    pub last_used: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SettingsSection {
    pub hotkey_modifiers: u32,
    pub hotkey_key: u32,
    #[serde(default = "default_search_modifiers")]
    pub search_hotkey_modifiers: u32,
    #[serde(default = "default_search_key")]
    pub search_hotkey_key: u32,
    pub theme: String,
    pub lang: String,
    /// 是否自动检查更新；旧配置没有这个字段时补 true。
    pub check_updates: bool,
    /// 图标尺寸档位：`compact` / `normal` / `large`。
    pub density: String,
    /// 是否在面板顶部显示「最近常用」栏。
    pub show_recent: bool,
    /// 前台全屏应用运行时是否跳过唤出。
    pub ignore_fullscreen: bool,
    #[serde(default)]
    pub locked: bool,
    /// 多屏唤出位置策略：`cursor` / `primary`。
    pub monitor: String,
    #[serde(default = "default_true")]
    pub takeover_desktop: bool,
    pub backdrop: BackdropStyle,
    pub theme_mode: ThemeMode,
    #[serde(default = "default_true")]
    pub hover_unroll: bool,
    #[serde(default)]
    pub auto_hide_titles: bool,
    pub double_click_hide: bool,
    pub snap_to_edges: bool,
    pub snap_distance: i32,
    pub fence_opacity: f32,
}

fn default_true() -> bool {
    true
}

fn default_search_modifiers() -> u32 {
    3
}
fn default_search_key() -> u32 {
    0x46
}

impl Default for SettingsSection {
    fn default() -> Self {
        Self {
            search_hotkey_modifiers: default_search_modifiers(),
            search_hotkey_key: default_search_key(),
            hotkey_modifiers: 0x0003, // Ctrl + Alt
            hotkey_key: 0x20,         // Space
            theme: "space".to_string(),
            lang: "auto".to_string(),
            check_updates: true,
            density: "normal".into(),
            show_recent: true,
            ignore_fullscreen: true,
            locked: false,
            monitor: "cursor".into(),
            takeover_desktop: true,
            backdrop: BackdropStyle::default(),
            theme_mode: ThemeMode::default(),
            hover_unroll: true,
            auto_hide_titles: false,
            double_click_hide: true,
            snap_to_edges: true,
            snap_distance: 12,
            fence_opacity: 0.85,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ItemEntry {
    pub path: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GroupEntry {
    #[serde(default, skip_serializing_if = "is_false")]
    pub frameless: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fallback: bool,
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub always_on_top: bool,
    #[serde(default)]
    pub paths: Vec<String>,
    /// 自动归组规则：扩展名（如 `.pdf`）或名称关键字（如 `会议`）。
    #[serde(default)]
    pub rules: Vec<String>,
    /// 分组强调色标 key（如 `blue` / `green`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<BackdropStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<FenceBounds>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PortalEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<BackdropStyle>,
    pub dir: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub always_on_top: bool,
    /// `folder` / `name` / `time`。
    #[serde(default)]
    pub sort: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<FenceBounds>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FenceBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackdropStyle {
    #[default]
    LiquidGlass,
    Acrylic,
    Mica,
    MicaAlt,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            settings: SettingsSection::default(),
            items: vec![],
            groups: vec![],
            portals: vec![],
            custom: vec![],
            hidden: vec![],
            onboarded: false,
            usage: Default::default(),
        }
    }
}

// 同目录替换，避免跨卷移动或直接截断原件。
pub(super) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_added_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub(super) fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn supported(mut config: Config) -> io::Result<Config> {
    if config.version > CONFIG_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            super::i18n::t("配置来自更高版本", "Settings were saved by a newer version"),
        ));
    }
    config.version = CONFIG_VERSION;
    Ok(config)
}

pub fn parse_import_bytes(bytes: &[u8]) -> io::Result<Config> {
    // serde 也允许按字段顺序解码数组，避免误把空数组导入为默认配置。
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            super::i18n::t("配置必须是 JSON 对象", "Settings must be a JSON object"),
        ));
    }
    supported(
        serde_json::from_slice(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
    )
}

pub fn export_to_path(path: &Path, config: &Config) -> io::Result<()> {
    replace(path, &serde_json::to_vec_pretty(config)?)
}

pub fn load_from_path(path: &Path) -> io::Result<Config> {
    let primary = read(path)?;
    if let Some(bytes) = &primary {
        if let Ok(config) = serde_json::from_slice(bytes) {
            return supported(config);
        }
        replace(&path.with_extension("broken.json"), bytes)?;
    }
    if let Some(bytes) = read(&path.with_added_extension("bak"))? {
        let config = supported(serde_json::from_slice(&bytes)?)?;
        replace(path, &bytes)?;
        return Ok(config);
    }
    Ok(Config::default())
}

pub fn save_to_path(path: &Path, config: &Config) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(&supported(config.clone())?)?;
    if let Some(previous) = read(path)? {
        match serde_json::from_slice(&previous) {
            Ok(old) => {
                supported(old)?;
                replace(&path.with_added_extension("bak"), &previous)?;
            }
            Err(_) => replace(&path.with_extension("broken.json"), &previous)?,
        }
    }
    replace(path, &bytes)
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_fences_default_to_unpinned_and_omit_false() {
        let config = parse_import_bytes(include_bytes!("fixtures/config.json")).unwrap();
        assert!(!config.groups[0].always_on_top);
        assert!(!config.portals[0].always_on_top);
        let json = serde_json::to_value(config).unwrap();
        for kind in ["groups", "portals"] {
            assert!(json[kind][0].get("always_on_top").is_none());
        }
    }

    #[test]
    fn frameless_legacy_and_round_trip() {
        let mut g: GroupEntry = serde_json::from_str(r#"{"name":"旧分组"}"#).unwrap();
        assert!(!g.frameless);
        assert!(serde_json::to_value(&g).unwrap().get("frameless").is_none());
        g.frameless = true;
        let json = serde_json::to_string(&g).unwrap();
        assert_eq!(serde_json::from_str::<GroupEntry>(&json).unwrap(), g);
    }

    #[test]
    fn import_039() {
        let c = parse_import_bytes(include_bytes!("fixtures/v0.3.9-items.json")).unwrap();
        assert_eq!(c.items[1].name, "Y");
        assert_eq!(c.version, CONFIG_VERSION);
        assert_eq!(
            parse_import_bytes(br#"{"version":0}"#).unwrap().version,
            CONFIG_VERSION
        );
    }
    #[test]
    fn import_040() {
        let c=parse_import_bytes(br#"{"version":1,"settings":{"theme_mode":"Dark"},"groups":[{"name":"Docs","bounds":{"x":-900,"y":20,"width":320,"height":200}}]}"#).unwrap();
        assert_eq!(c.settings.theme_mode, ThemeMode::Dark);
        assert_eq!(c.groups[0].bounds.unwrap().x, -900);
    }
    #[test]
    fn import_future() {
        assert_eq!(
            parse_import_bytes(br#"{"version":99}"#).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }
    #[test]
    fn import_malformed() {
        for input in ["{", "[]", r#"{"groups":false}"#] {
            assert_eq!(
                parse_import_bytes(input.as_bytes()).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }
    const LEGACY: &str = include_str!("fixtures/config.json");

    #[test]
    fn legacy_titles_remain_visible() {
        let config: Config = serde_json::from_str(LEGACY).unwrap();
        assert!(!config.settings.auto_hide_titles);
    }

    #[test]
    fn legacy_missing_fields() {
        // 原样提取自 v0.3.9 的 store.rs 测试（e7ec3d1）。
        let c: Config = serde_json::from_str(include_str!("fixtures/v0.3.9-items.json")).unwrap();
        assert_eq!(c.items[0].path, r"C:\x");
        assert_eq!(c.items[0].name, "");
        assert_eq!(c.items[1].name, "Y");
        assert!(c.settings.hover_unroll);
        assert_eq!(c.settings, SettingsSection::default());
        assert!(c.usage.is_empty());
    }

    #[test]
    fn legacy_layout_and_fullscreen_defaults() {
        let mut legacy: serde_json::Value = serde_json::from_str(LEGACY).unwrap();
        legacy["settings"]
            .as_object_mut()
            .unwrap()
            .remove("ignore_fullscreen");
        let c: Config = serde_json::from_value(legacy).unwrap();
        assert!(!c.settings.locked);
        assert!(c.settings.ignore_fullscreen);
    }

    #[test]
    fn fence_opacity_round_trip() {
        let mut config: Config = serde_json::from_str(LEGACY).unwrap();
        assert_eq!(config.groups[0].opacity, None);
        assert_eq!(config.portals[0].opacity, None);
        let saved = serde_json::to_value(&config).unwrap();
        for key in ["groups", "portals"] {
            assert!(saved[key][0].get("opacity").is_none());
        }
        config.groups[0].opacity = Some(0.55);
        config.portals[0].opacity = Some(0.95);
        let json = serde_json::to_string(&config).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), config);
    }

    #[test]
    fn fence_backdrop_round_trip() {
        let mut config: Config = serde_json::from_str(LEGACY).unwrap();
        assert_eq!(config.groups[0].backdrop, None);
        assert_eq!(config.portals[0].backdrop, None);
        let saved = serde_json::to_value(&config).unwrap();
        for key in ["groups", "portals"] {
            assert!(saved[key][0].get("backdrop").is_none());
        }
        config.groups[0].backdrop = Some(BackdropStyle::Mica);
        config.portals[0].backdrop = Some(BackdropStyle::MicaAlt);
        let json = serde_json::to_string(&config).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), config);
    }

    #[test]
    fn legacy_search_hotkey() {
        let mut config: Config = serde_json::from_str(LEGACY).unwrap();
        let s = &mut config.settings;
        assert_eq!((s.search_hotkey_modifiers, s.search_hotkey_key), (3, 0x46));
        (s.search_hotkey_modifiers, s.search_hotkey_key) = (6, 0x4b);
        let json = serde_json::to_string(&config).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), config);
    }

    #[test]
    fn desktop_and_material_defaults_round_trip() {
        let mut settings = SettingsSection::default();
        assert_eq!(settings.backdrop, BackdropStyle::LiquidGlass);
        assert!(settings.takeover_desktop);
        for enabled in [true, false] {
            settings.takeover_desktop = enabled;
            let json = serde_json::to_value(&settings).unwrap();
            assert_eq!(json["backdrop"], "LiquidGlass");
            assert_eq!(json["takeover_desktop"], enabled);
            assert_eq!(
                serde_json::from_value::<SettingsSection>(json).unwrap(),
                settings
            );
        }
        for (name, style) in [
            ("Acrylic", BackdropStyle::Acrylic),
            ("Mica", BackdropStyle::Mica),
            ("MicaAlt", BackdropStyle::MicaAlt),
        ] {
            let old: SettingsSection =
                serde_json::from_value(serde_json::json!({"backdrop": name})).unwrap();
            assert_eq!(old.backdrop, style);
            assert!(old.takeover_desktop);
        }
    }

    #[test]
    fn legacy_round_trip() {
        let mut c: Config = serde_json::from_str(LEGACY).unwrap();
        assert!(!c.settings.ignore_fullscreen);
        assert_eq!(c.settings.backdrop, BackdropStyle::LiquidGlass);
        assert!(c.settings.takeover_desktop);
        assert_eq!(c.settings.theme_mode, ThemeMode::System);
        assert!(c.settings.double_click_hide && c.settings.snap_to_edges);
        assert!(c.settings.hover_unroll);
        c.settings.hover_unroll = false;
        assert_eq!(c.settings.snap_distance, 12);
        assert_eq!(c.settings.fence_opacity, 0.85);
        let mut saved = serde_json::to_value(&c).unwrap();
        let settings = saved["settings"].as_object_mut().unwrap();
        assert_eq!(
            settings.remove("locked"),
            Some(serde_json::Value::Bool(false))
        );
        for key in [
            "search_hotkey_modifiers",
            "search_hotkey_key",
            "takeover_desktop",
            "backdrop",
            "theme_mode",
            "hover_unroll",
            "auto_hide_titles",
            "double_click_hide",
            "snap_to_edges",
            "snap_distance",
            "fence_opacity",
        ] {
            settings.remove(key);
        }
        assert_eq!(
            saved,
            serde_json::from_str::<serde_json::Value>(LEGACY).unwrap()
        );
        c.settings.locked = true;
        c.settings.backdrop = BackdropStyle::MicaAlt;
        c.settings.theme_mode = ThemeMode::Dark;
        let bounds = Some(FenceBounds {
            x: -800,
            y: 10,
            width: 300,
            height: 450,
        });
        c.groups[0].bounds = bounds;
        c.portals[0].bounds = bounds;
        let bytes = serde_json::to_vec(&c).unwrap();
        assert_eq!(serde_json::from_slice::<Config>(&bytes).unwrap(), c);
    }

    #[test]
    fn export_and_import_with_backup() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("litefences-export-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("config.json");
        let export = dir.join("export.json");
        fs::write(&path, LEGACY)?;
        fs::write(&export, b"old")?;
        let config = Config::default();
        export_to_path(&export, &config)?;
        let bytes = fs::read(&export)?;
        assert_eq!(bytes, serde_json::to_vec_pretty(&config)?);
        assert!(!export.with_added_extension("bak").exists());
        save_to_path(&path, &parse_import_bytes(&bytes)?)?;
        assert_eq!(load_from_path(&path)?, config);
        assert_eq!(
            fs::read_to_string(path.with_added_extension("bak"))?,
            LEGACY
        );
        fs::remove_dir_all(dir)
    }
    #[test]
    fn atomic_save_and_recovery() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "litefences-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("config.json");
        let bak = dir.join("config.json.bak");
        assert_eq!(load_from_path(&path)?, Config::default());
        fs::create_dir(&dir)?;
        fs::write(&path, LEGACY)?;
        let old = load_from_path(&path)?;
        let mut new = old.clone();
        new.settings.snap_distance = 24;
        save_to_path(&path, &new)?;
        assert_eq!(load_from_path(&path)?, new);
        assert_eq!(fs::read_to_string(&bak)?, LEGACY);
        save_to_path(&path, &old)?;
        fs::write(&path, [0xff])?;
        assert_eq!(load_from_path(&path)?, new);
        assert_eq!(fs::read(&path)?, fs::read(&bak)?);
        assert_eq!(fs::read(dir.join("config.broken.json"))?, [0xff]);
        assert_eq!(fs::read_dir(&dir)?.count(), 3);
        fs::remove_file(&path)?;
        assert_eq!(load_from_path(&path)?, new);
        fs::write(&path, r#"{"version":99}"#)?;
        assert_eq!(
            load_from_path(&path).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
        assert!(save_to_path(&path, &new).is_err());
        fs::remove_dir_all(dir)
    }
}

#[test]
fn atomic_replace_failure_keeps_original() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("litefences-atomic-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("config.json");
    replace(&path, b"first")?;
    let tmp = path.with_added_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, b"busy")?;
    assert!(replace(&path, b"second").is_err());
    assert_eq!(fs::read(&path)?, b"first");
    assert_eq!(fs::read(&tmp)?, b"busy");
    fs::remove_file(tmp)?;
    replace(&path, b"second")?;
    assert_eq!(fs::read(&path)?, b"second");
    fs::remove_dir_all(dir)
}
