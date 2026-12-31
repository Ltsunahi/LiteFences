//! 独立自检，不进入常规启动流程。
use super::{log, reset_layout};
use crate::{
    model::{
        config::{Config, load_from_path, save_to_path},
        groups, i18n,
        icon_cache::{ICON_BYTES, IconCache},
        layout,
        snapshots::SnapshotStore,
        topology::{TopologyStore, topology_key},
    },
    win32::{d2d::D2dShared, desktop_host as host},
};
use std::{env, fs, path::Path};

fn verify_reset(path: &Path, before: &Config) -> bool {
    let mut config = before.clone();
    if let Err(e) = reset_layout(path, &mut config) {
        log(&format!("--reset-layout {e}"));
        return false;
    }
    config.groups[0].bounds.is_some()
        && load_from_path(path).is_ok_and(|v| v == config)
        && SnapshotStore::load_from_path(&path.with_file_name("snapshots.json")).is_ok_and(
            |store| {
                store.snapshots.first().is_some_and(|snap| {
                    snap.groups == before.groups && snap.portals == before.portals
                })
            },
        )
}

pub fn run_self_test(reset: bool) -> i32 {
    let dir = env::temp_dir().join(format!("litefences-self-test-{}", std::process::id()));
    let mut c = Config::default();
    c.groups.push(groups::new_group("其它".into()));
    let areas = host::enumerate_monitor_work_areas();
    let (config, snapshots, icons, topology) = if fs::create_dir(&dir).is_ok() {
        let path = dir.join("config.json");
        let config = save_to_path(&path, &c).is_ok() && load_from_path(&path).is_ok_and(|v| v == c);

        let config = config && (!reset || verify_reset(&path, &c));
        let path = dir.join("snapshots.json");
        let mut store = SnapshotStore::default();
        store.capture("自检".into(), 1, &c);
        let snapshots = store.snapshots.len() == 1
            && store.save_to_path(&path).is_ok()
            && SnapshotStore::load_from_path(&path).is_ok_and(|v| v == store);

        let path = dir.join("topologies.json");
        let key = topology_key(&areas);
        let mut store = TopologyStore::default();
        let (area, dpi) = host::primary_work_area();
        groups::prepare(&mut c, area, dpi);
        store.record(key.clone(), 1, &c);
        let mut restored = c.clone();
        restored.groups[0].bounds = None;
        let topology = store.save_to_path(&path).is_ok()
            && TopologyStore::load_from_path(&path).apply(&key, 2, &mut restored)
            && restored == c;

        let path = dir.join("icons.bin");
        let mut cache = IconCache::default();
        let pixels = vec![42; ICON_BYTES];
        cache.put("桌面".into(), 1, 2, pixels.clone());
        let icons = cache.save(&path).is_ok()
            && IconCache::load(&path).get("桌面", 1, 2) == Some(pixels.as_slice());
        let _ = fs::remove_dir_all(&dir);
        (config, snapshots, icons, topology)
    } else {
        (false, false, false, false)
    };
    let language = i18n::resolve_is_english("en", true)
        && !i18n::resolve_is_english("zh", false)
        && i18n::resolve_is_english("auto", false)
        && !i18n::resolve_is_english("auto", true);
    let version = crate::model::version::is_newer_version("0.3.9", "v0.4.0")
        && !crate::model::version::is_newer_version("0.4.0", "v0.4.0");
    let d2d = D2dShared::new().is_ok();
    let monitors = !areas.is_empty()
        && areas
            .iter()
            .all(|(a, d)| a.width > 0 && a.height > 0 && *d > 0);
    let layout = monitors
        && areas
            .iter()
            .all(|&(a, d)| layout::auto_place_fences(3, a, d).len() == 3);
    let failures = [
        config, snapshots, icons, topology, language, version, d2d, monitors, layout,
    ]
    .into_iter()
    .filter(|v| !*v)
    .count() as i32;
    let summary = format!(
        "config={config} reset_layout_requested={reset} d2d={d2d} monitors={monitors} layout={layout} topology={topology} snapshots={snapshots} icons={icons} i18n={language} version={version} failures={failures}"
    );
    log(&summary);
    println!("{summary}");
    failures
}
