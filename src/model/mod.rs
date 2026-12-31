pub mod autostart;
pub mod color;
pub mod config;
#[cfg(any(windows, test))]
pub(crate) mod drag;
pub mod groups;
pub mod i18n;
pub mod icon_cache;
#[cfg(any(windows, test))]
pub(crate) mod icon_pixels;
pub mod layout;
pub mod rules;
pub mod settings;
#[cfg(any(windows, test))]
pub(crate) mod shell_paths;
pub mod snapshots;
pub mod topology;
pub mod undo;
pub mod version;
