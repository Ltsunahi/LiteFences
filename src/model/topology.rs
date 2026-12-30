//! 按显示器工作区与 DPI 记忆窗口布局。
use super::{
    config::{self, Config, FenceBounds},
    groups,
    layout::RectI,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::Path};

pub const MAX_PROFILES: usize = 8;

pub fn topology_key(monitors: &[(RectI, u32)]) -> String {
    let mut sorted = monitors.to_vec();
    sorted.sort_unstable_by_key(|&(r, dpi)| (r.x, r.y, r.width, r.height, dpi));
    sorted
        .iter()
        .map(|(r, dpi)| format!("{},{},{}x{}@{dpi}", r.x, r.y, r.width, r.height))
        .collect::<Vec<_>>()
        .join("|")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FencePlacement {
    pub bounds: FenceBounds,
    pub collapsed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyProfile {
    pub last_used_unix: u64,
    pub groups: BTreeMap<String, FencePlacement>,
    pub portals: BTreeMap<String, FencePlacement>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyStore {
    pub profiles: BTreeMap<String, TopologyProfile>,
}

impl TopologyStore {
    pub fn load_from_path(path: &Path) -> Self {
        let mut store: Self = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        store.trim(None);
        store
    }

    pub fn save_to_path(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        config::replace(path, &serde_json::to_vec_pretty(self)?)
    }

    fn trim(&mut self, current: Option<&str>) {
        if self.profiles.len() > MAX_PROFILES {
            let mut entries: Vec<_> = self
                .profiles
                .iter()
                // 同一秒内切换多次时优先保留当前布局。
                .map(|(key, p)| (p.last_used_unix, Some(key.as_str()) == current, key.clone()))
                .collect();
            entries.sort_unstable();
            for (_, _, key) in entries.into_iter().take(self.profiles.len() - MAX_PROFILES) {
                self.profiles.remove(&key);
            }
        }
    }

    pub fn record(&mut self, key: String, now_unix: u64, config: &Config) {
        let mut profile = TopologyProfile {
            last_used_unix: now_unix,
            ..Default::default()
        };
        for g in &config.groups {
            if let Some(bounds) = g.bounds {
                profile.groups.insert(
                    groups::key(&g.name),
                    FencePlacement {
                        bounds,
                        collapsed: g.collapsed,
                    },
                );
            }
        }
        for p in &config.portals {
            if let Some(bounds) = p.bounds {
                profile.portals.insert(
                    groups::key(&p.dir),
                    FencePlacement {
                        bounds,
                        collapsed: p.collapsed,
                    },
                );
            }
        }
        self.profiles.insert(key.clone(), profile);
        self.trim(Some(&key));
    }

    pub fn apply(&mut self, key: &str, now_unix: u64, config: &mut Config) -> bool {
        let Some(profile) = self.profiles.get_mut(key) else {
            return false;
        };
        profile.last_used_unix = now_unix;
        for g in &mut config.groups {
            if let Some(saved) = profile.groups.get(&groups::key(&g.name)) {
                g.bounds = Some(saved.bounds);
                g.collapsed = saved.collapsed;
            }
        }
        for p in &mut config.portals {
            if let Some(saved) = profile.portals.get(&groups::key(&p.dir)) {
                p.bounds = Some(saved.bounds);
                p.collapsed = saved.collapsed;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: (RectI, u32) = (
        RectI {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1040,
        },
        96,
    );
    const MAIN: (RectI, u32) = (
        RectI {
            x: 0,
            y: 0,
            width: 2560,
            height: 1392,
        },
        120,
    );

    #[test]
    fn canonical_key() {
        let key = topology_key(&[MAIN, LEFT]);
        assert_eq!(key, "-1920,0,1920x1040@96|0,0,2560x1392@120");
        assert_eq!(key, topology_key(&[LEFT, MAIN]));
        assert_ne!(key, topology_key(&[LEFT, (MAIN.0, 96)]));
        assert_eq!(topology_key(&[]), "");
    }

    fn sample() -> Config {
        serde_json::from_str(r#"{"groups":[{"name":"Docs","bounds":{"x":20,"y":40,"width":300,"height":220}}],"portals":[{"dir":"C:/Work","collapsed":true,"bounds":{"x":500,"y":90,"width":400,"height":300}}]}"#).unwrap()
    }

    #[test]
    fn switch_layouts_preserves_new_fences() {
        let single = topology_key(&[MAIN]);
        let dual = topology_key(&[LEFT, MAIN]);
        let mut store = TopologyStore::default();
        let mut c = sample();
        store.record(single.clone(), 1, &c);
        assert!(!store.apply(&dual, 2, &mut c));
        assert_eq!(c, sample());
        c.groups[0].bounds.as_mut().unwrap().x = -900;
        c.groups[0].collapsed = true;
        c.portals[0].bounds.as_mut().unwrap().height = 500;
        c.portals[0].collapsed = false;
        store.record(dual.clone(), 3, &c);
        c.groups[0].name = "DOCS".into();
        c.portals[0].dir = r"c:\work".into();
        c.groups.insert(0, groups::new_group("新组".into()));
        let mut portal = c.portals[0].clone();
        portal.dir = "D:/new".into();
        c.portals.push(portal);
        let dual_config = c.clone();
        assert!(store.apply(&single, 4, &mut c));
        assert_eq!(store.profiles[&single].last_used_unix, 4);
        assert_eq!(c.groups[1].bounds, sample().groups[0].bounds);
        assert!(!c.groups[1].collapsed);
        assert_eq!(c.portals[0].bounds, sample().portals[0].bounds);
        assert!(c.portals[0].collapsed);
        assert_eq!(c.groups[0], dual_config.groups[0]);
        assert_eq!(c.portals[1], dual_config.portals[1]);
        assert!(store.apply(&dual, 5, &mut c));
        assert_eq!(c, dual_config);
    }

    #[test]
    fn evicts_least_recently_used() {
        let mut store = TopologyStore::default();
        let mut c = sample();
        for i in 0..8 {
            store.record(i.to_string(), i, &c);
        }
        assert!(store.apply("0", 9, &mut c));
        store.record("8".into(), 10, &c);
        assert_eq!(store.profiles.len(), 8);
        assert!(!store.profiles.contains_key("1"));
        assert!(store.profiles.contains_key("0"));
    }

    #[test]
    fn same_second_keeps_current_layout() {
        let mut store = TopologyStore::default();
        let c = sample();
        for i in (0..=MAX_PROFILES).rev() {
            store.record(i.to_string(), 1, &c);
        }
        assert_eq!(store.profiles.len(), MAX_PROFILES);
        assert!(store.profiles.contains_key("0"));
    }

    #[test]
    fn round_trip_and_invalid_files() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("litefences-topology-{}", std::process::id()));
        let path = dir.join("topologies.json");
        let mut store = TopologyStore::default();
        assert_eq!(TopologyStore::load_from_path(&path), store);
        store.record(topology_key(&[MAIN]), 1, &sample());
        store.save_to_path(&path)?;
        store.record(topology_key(&[LEFT, MAIN]), 2, &sample());
        store.save_to_path(&path)?;
        assert_eq!(TopologyStore::load_from_path(&path), store);
        fs::write(&path, b"{")?;
        assert_eq!(
            TopologyStore::load_from_path(&path),
            TopologyStore::default()
        );
        fs::remove_file(path)?;
        fs::remove_dir(dir)
    }
}
