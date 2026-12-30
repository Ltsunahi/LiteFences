use super::config::{Config, GroupEntry, PortalEntry, read, replace};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

pub const MAX_SNAPSHOTS: usize = 10;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayoutSnapshot {
    pub name: String,
    pub created_unix: u64,
    pub groups: Vec<GroupEntry>,
    pub portals: Vec<PortalEntry>,
}

#[derive(Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapshotStore {
    pub snapshots: Vec<LayoutSnapshot>,
}

impl SnapshotStore {
    pub fn load_from_path(path: &Path) -> io::Result<Self> {
        let mut store: Self = read(path)?
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        store.snapshots.truncate(MAX_SNAPSHOTS);
        Ok(store)
    }

    pub fn save_to_path(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        replace(path, &serde_json::to_vec_pretty(self)?)
    }

    pub fn clear(&mut self) -> bool {
        let changed = !self.snapshots.is_empty();
        self.snapshots.clear();
        changed
    }

    pub fn capture(&mut self, name: String, created_unix: u64, config: &Config) {
        self.snapshots.insert(
            0,
            LayoutSnapshot {
                name,
                created_unix,
                groups: config.groups.clone(),
                portals: config.portals.clone(),
            },
        );
        self.snapshots.truncate(MAX_SNAPSHOTS);
    }
}

pub fn apply_snapshot(config: &mut Config, snapshot: &LayoutSnapshot) {
    config.groups.clone_from(&snapshot.groups);
    config.portals.clone_from(&snapshot.portals);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{config::FenceBounds, groups::new_group};

    fn layout() -> Config {
        let bounds = Some(FenceBounds {
            x: -90,
            y: 40,
            width: 320,
            height: 240,
        });
        let mut group = new_group("文件".into());
        group.bounds = bounds;
        group.paths.push("a.txt".into());
        group.collapsed = true;
        Config {
            groups: vec![group],
            portals: vec![PortalEntry {
                name: "目录".into(),
                dir: "D:/docs".into(),
                sort: "name".into(),
                bounds,
                always_on_top: false,
                collapsed: true,
                color: None,
                opacity: None,
                backdrop: None,
            }],
            ..Config::default()
        }
    }

    #[test]
    fn reset_and_restore_group_and_portal() {
        use crate::model::{
            groups,
            layout::{Density, RectI, auto_place_fences_sized},
        };
        let mut config = layout();
        config.groups[0].fallback = true;
        config.settings.locked = true;
        let before = config.clone();
        let mut store = SnapshotStore::default();
        store.capture("重置前".into(), 1, &config);
        let area = RectI {
            x: 0,
            y: 35,
            width: 1600,
            height: 900,
        };
        groups::reset_layout(&mut config, area, 144, &[1, 30]);
        let positions = auto_place_fences_sized(&[1, 30], area, 144, Density::Normal);
        assert_eq!(config.groups[0].bounds, Some(positions[0]));
        assert_eq!(config.portals[0].bounds, Some(positions[1]));
        assert_eq!(config.groups[0].paths, before.groups[0].paths);
        assert!(config.groups[0].collapsed && config.portals[0].collapsed);
        apply_snapshot(&mut config, &store.snapshots[0]);
        assert_eq!(config, before);
    }

    #[test]
    fn round_trip() -> io::Result<()> {
        let path =
            std::env::temp_dir().join(format!("litefences-snapshots-{}.json", std::process::id()));
        let mut store = SnapshotStore::default();
        store.capture("工作".into(), 1, &layout());
        store.save_to_path(&path)?;
        store.capture("阅读".into(), 2, &layout());
        store.save_to_path(&path)?;
        assert_eq!(SnapshotStore::load_from_path(&path)?, store);
        fs::remove_file(path)
    }

    #[test]
    fn clear_reports_only_removed_snapshots() {
        let mut store = SnapshotStore::default();
        store.capture("工作".into(), 1, &layout());
        store.capture("阅读".into(), 2, &layout());
        assert!(store.clear());
        assert!(store.snapshots.is_empty());
        assert!(!store.clear());
    }

    #[test]
    fn evicts_oldest() {
        let mut store = SnapshotStore::default();
        for n in 0..12 {
            store.capture(n.to_string(), n, &Config::default());
        }
        assert_eq!(store.snapshots.len(), 10);
        assert_eq!(store.snapshots[0].created_unix, 11);
        assert_eq!(store.snapshots[9].created_unix, 2);
    }

    #[test]
    fn corrupt_file_returns_empty_store() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!(
            "litefences-corrupt-snapshots-{}.json",
            std::process::id()
        ));
        fs::write(&path, b"{")?;
        assert!(SnapshotStore::load_from_path(&path)?.snapshots.is_empty());
        fs::remove_file(path)
    }

    #[test]
    fn apply_snapshot_only_replaces_layout() {
        let mut store = SnapshotStore::default();
        let mut expected = layout();
        store.capture("原布局".into(), 1, &expected);
        expected.hidden.push("b.txt".into());
        let mut current = expected.clone();
        current.groups = vec![new_group("临时".into())];
        current.portals.clear();
        apply_snapshot(&mut current, &store.snapshots[0]);
        assert_eq!(current, expected);
    }
}
