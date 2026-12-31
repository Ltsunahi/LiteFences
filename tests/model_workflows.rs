use litefences::model::{
    config::{self, ItemEntry},
    groups,
    icon_cache::{ICON_BYTES, IconCache},
    layout::{self, Density, FenceLayout, RectI},
    snapshots::{self, SnapshotStore},
    topology::{TopologyStore, topology_key},
    undo::UndoStack,
};
use std::{fs, io, path::Path};

fn assert_inside(area: RectI, rect: RectI) {
    assert!(rect.width > 0 && rect.height > 0);
    assert!(area.contains(rect.x, rect.y));
    assert!(rect.right() <= area.right() && rect.bottom() <= area.bottom());
}

#[test]
fn legacy_layout_survives_undocking_and_redocking() -> io::Result<()> {
    // 完整旧版样本包含一个普通分组和一个文件夹入口。
    let mut config =
        config::parse_import_bytes(include_bytes!("../src/model/fixtures/config.json"))?;
    assert_eq!(config.version, config::CONFIG_VERSION);
    assert_eq!(config.groups[0].paths, [r"C:\Tools\a.exe"]);
    assert_eq!(config.groups[0].opacity, None);
    assert_eq!(config.portals[0].opacity, None);
    assert!(config.settings.hover_unroll);

    let laptop = RectI {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let external = RectI {
        x: laptop.right(),
        y: 0,
        width: 2560,
        height: 1440,
    };
    let counts = [config.groups[0].paths.len(), 36];
    let positions = layout::auto_place_fences_sized(&counts, external, 120, Density::Large);
    assert_eq!(positions.len(), 2);
    assert!(positions[0].height < positions[1].height);
    assert!(!RectI::from(positions[0]).intersects(positions[1].into()));
    groups::reset_layout(&mut config, external, 120, &counts);
    assert_eq!(config.groups[0].bounds, Some(positions[0]));
    assert_eq!(config.portals[0].bounds, Some(positions[1]));

    let dual = topology_key(&[(external, 120), (laptop, 144)]);
    let single = topology_key(&[(laptop, 144)]);
    let mut store = TopologyStore::default();
    store.record(dual, 1, &config);
    let original = config.clone();
    assert!(!store.apply(&single, 2, &mut config));
    for slot in [&mut config.groups[0].bounds, &mut config.portals[0].bounds] {
        let before = slot.unwrap();
        assert_inside(external, before.into());
        let after = layout::clamp_to_nearest_monitor(before, &[laptop], 216, 90);
        assert_inside(laptop, after.into());
        assert_eq!(after.x + after.width, laptop.right());
        assert_eq!((after.width, after.height), (before.width, before.height));
        *slot = Some(after);
    }
    config.groups[0].collapsed = false;
    config.portals[0].collapsed = true;
    store.record(single, 3, &config);
    let reconnected = topology_key(&[(laptop, 144), (external, 120)]);
    assert!(store.apply(&reconnected, 4, &mut config));
    assert_eq!(config, original);
    Ok(())
}

const COUNT: usize = 120;

fn check_marquee(layout: &FenceLayout) {
    let v = layout.viewport;
    let start = (v.x, v.y);
    let end = (v.right(), v.bottom());
    let visible: Vec<_> = layout
        .tiles
        .iter()
        .enumerate()
        .filter_map(|(i, tile)| tile.intersects(v).then_some(i))
        .collect();
    assert!(!visible.is_empty());
    assert_eq!(layout::tiles_in_marquee(layout, start, end), visible);
    assert_eq!(layout::tiles_in_marquee(layout, end, start), visible);
    assert_eq!(
        layout::tiles_in_scrolled_marquee(layout, start, end),
        visible
    );
    // 从最上方开始拖动，滚动时保留已离开视口的行。
    let anchor = (v.x, v.y - layout.scroll_y);
    let selected = layout::tiles_in_scrolled_marquee(layout, anchor, end);
    assert_eq!(selected, (0..=*visible.last().unwrap()).collect::<Vec<_>>());
    if layout.scroll_y == layout.max_scroll {
        assert_eq!(selected.len(), COUNT);
        assert!(visible.len() < COUNT);
    }
}

fn check_scroll(layout: &FenceLayout) {
    let v = layout.viewport;
    let max = layout.max_scroll;
    let travel = v.height - layout.thumb_height;
    assert!(max > 0 && travel > 0 && layout.thumb_height > 0);
    assert_eq!(layout::scroll_from_track_y(layout, v.y - 1), 0);
    assert_eq!(layout::scroll_from_track_y(layout, v.bottom() + 1), max);
    // 滑块中心取整最多偏半个像素，反算滚动量时还会再取整一次。
    let center = f64::from(layout.thumb_height) / 2.0
        + f64::from(travel) * f64::from(layout.scroll_y) / f64::from(max);
    let recovered = layout::scroll_from_track_y(layout, v.y + center.round() as i32);
    assert!((0..=max).contains(&recovered));
    assert!(2 * travel * (recovered - layout.scroll_y).abs() <= max + travel);
}

#[test]
fn scroll_marquee_and_navigation_with_120_icons() {
    for dpi in [96, 120, 144, 192] {
        for density in [Density::Compact, Density::Normal, Density::Large] {
            let compute =
                |scroll| layout::compute_fence_layout(640, 480, dpi, density, COUNT, scroll, false);
            let initial = compute(0);
            let max = initial.max_scroll;
            let mut previous = 0;
            for requested in [-100, 0, 1, max / 4, max / 2, max - 1, max, max + 100] {
                let l = compute(requested);
                assert_eq!(l.tiles.len(), COUNT);
                assert_eq!(l.max_scroll, max);
                assert_eq!(l.scroll_y, requested.clamp(0, max));
                assert!(l.scroll_y >= previous);
                previous = l.scroll_y;
                for rect in [
                    l.header,
                    l.menu_button_rect,
                    l.fold_button,
                    l.viewport,
                    l.scrollbar.unwrap(),
                ]
                .iter()
                .chain(&l.tiles)
                {
                    assert!(rect.width >= 0 && rect.height >= 0);
                }
                check_scroll(&l);
                check_marquee(&l);
                let last = COUNT - 1;
                assert_eq!(layout::move_selection(&l, None, 1, 0), Some(0));
                assert_eq!(layout::move_selection(&l, Some(0), -1, -1), Some(0));
                assert_eq!(layout::move_selection(&l, Some(last), 1, 1), Some(last));
                assert_eq!(layout::move_selection(&l, Some(0), 120, 120), Some(last));
                assert_eq!(layout::move_selection(&l, Some(last), -120, -120), Some(0));
            }
        }
    }
}

fn check_icon_cache(config: &config::Config, file: &Path) -> io::Result<()> {
    let icon = groups::custom_icon_for(config, r"C:\x").unwrap();
    let key = groups::key(icon);
    let old = groups::key(r"C:\old.ico");
    let pixels = vec![128; ICON_BYTES];
    let mut cache = IconCache::default();
    cache.put(key.clone(), 10, 512, pixels.clone());
    cache.put(old.clone(), 9, 256, pixels.clone());
    cache.save(file)?;
    let mut cache = IconCache::load(file);
    assert!(!cache.is_dirty());
    assert!(cache.get(&old, 9, 256).is_some());
    let keep = config
        .items
        .iter()
        .filter_map(|item| item.icon.as_deref())
        .map(groups::key)
        .collect();
    cache.prune(&keep);
    assert!(cache.is_dirty());
    cache.save(file)?;
    assert!(!cache.is_dirty());
    let mut cache = IconCache::load(file);
    assert_eq!(cache.get(&key, 10, 512), Some(pixels.as_slice()));
    assert_eq!(cache.get(&old, 9, 256), None);
    cache.prune(&keep);
    assert!(!cache.is_dirty());
    Ok(())
}

#[test]
fn edit_history_snapshot_export_and_cache() -> io::Result<()> {
    let mut config =
        config::parse_import_bytes(include_bytes!("../src/model/fixtures/v0.3.9-items.json"))?;
    config.groups = vec![
        groups::new_group("收件箱".into()),
        groups::new_group("工具".into()),
    ];
    let target = r"C:\tools.exe";
    config.items.insert(
        0,
        ItemEntry {
            path: target.into(),
            name: "工具箱".into(),
            icon: None,
        },
    );
    groups::attach(&mut config, 1, target.into());
    let selected = [String::from(r"C:\x"), String::from(r"C:\y")];
    for path in &selected {
        groups::attach(&mut config, 0, path.clone());
    }
    assert!(groups::move_to_group(&mut config, 1, &selected));
    assert!(config.groups[0].paths.is_empty());
    assert_eq!(config.groups[1].paths, [target, r"C:\x", r"C:\y"]);
    assert!(groups::reorder_in_group(&mut config, 1, &selected, target));
    assert_eq!(
        config
            .items
            .iter()
            .map(|item| item.path.as_str())
            .collect::<Vec<_>>(),
        [r"C:\x", r"C:\y", target]
    );
    let icon = r"D:\图标\编辑器.ico";
    assert!(groups::set_item_name(
        &mut config,
        &selected[0],
        "编辑器".into()
    ));
    assert!(groups::set_item_icon(
        &mut config,
        &selected[0],
        Some(icon.into())
    ));
    assert_eq!(config.items[0].name, "编辑器");
    assert_eq!(groups::custom_icon_for(&config, &selected[0]), Some(icon));

    let dir = std::env::temp_dir().join(format!("litefences-workflow-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let file = dir.join("snapshots.json");
    let mut store = SnapshotStore::default();
    store.capture("常用布局".into(), 42, &config);
    store.save_to_path(&file)?;
    let edited = config.clone();
    assert!(groups::move_to_group(&mut config, 0, &selected));
    config.groups[1].collapsed = true;
    let saved = SnapshotStore::load_from_path(&file)?;
    snapshots::apply_snapshot(&mut config, &saved.snapshots[0]);
    assert_eq!(config, edited);

    let mut history = UndoStack::default();
    for step in 1..=21 {
        history.push(config.clone());
        assert!(groups::set_item_name(
            &mut config,
            &selected[0],
            format!("编辑器 {step}")
        ));
    }
    let latest = config.clone();
    for step in (1..=20).rev() {
        assert!(history.undo(&mut config));
        assert_eq!(config.items[0].name, format!("编辑器 {step}"));
    }
    assert!(!history.undo(&mut config));
    for step in 2..=21 {
        assert!(history.redo(&mut config));
        assert_eq!(config.items[0].name, format!("编辑器 {step}"));
    }
    assert!(!history.redo(&mut config));
    assert_eq!(config, latest);

    let export = dir.join("export.json");
    config::export_to_path(&export, &config)?;
    let imported = config::parse_import_bytes(&fs::read(export)?)?;
    assert_eq!(imported, latest);
    check_icon_cache(&imported, &dir.join("icons.bin"))?;
    fs::remove_dir_all(dir)
}

#[test]
fn pinned_fences_survive_snapshot_navigation_and_cleanup() -> io::Result<()> {
    use layout::SelectionJump::{First, Last, PageDown, PageUp};
    let mut config =
        config::parse_import_bytes(include_bytes!("../src/model/fixtures/config.json"))?;
    config.groups[0].always_on_top = true;
    config.portals[0].always_on_top = true;
    config.groups[0].collapsed = false;
    let offline: Vec<_> = (1..COUNT)
        .map(|i| format!(r"C:\Tools\old{i}.exe"))
        .collect();
    for path in &offline {
        groups::attach(&mut config, 0, path.clone());
    }
    let mut restored = config::parse_import_bytes(&serde_json::to_vec(&config)?)?;
    assert_eq!(restored, config);
    let mut store = SnapshotStore::default();
    store.capture("置顶布局".into(), 1, &restored);
    restored.groups[0].always_on_top = false;
    restored.portals[0].always_on_top = false;
    let store: SnapshotStore = serde_json::from_slice(&serde_json::to_vec(&store)?)?;
    snapshots::apply_snapshot(&mut restored, &store.snapshots[0]);
    assert_eq!(restored, config);

    let area = RectI {
        x: 0,
        y: 0,
        width: 1280,
        height: 800,
    };
    let fit = |bounds, count| layout::fit_bounds_to_items(bounds, count, area, 96, Density::Normal);
    let count = restored.groups[0].paths.len();
    let full = fit(
        config::FenceBounds {
            width: 420,
            ..Default::default()
        },
        count,
    );
    assert_inside(area, full.into());
    let grid = layout::compute_fence_layout(
        full.width,
        full.height,
        96,
        Density::Normal,
        count,
        0,
        false,
    );
    let jump = |current, kind| layout::jump_selection(&grid, current, kind);
    let last = jump(None, Last);
    assert_eq!(last, Some(COUNT - 1));
    let first = jump(last, First);
    assert_eq!(first, Some(0));
    let next = jump(first, PageDown);
    assert!(first < next && next < last);
    assert_eq!(jump(next, PageUp), first);
    assert_eq!(jump(last, PageDown), last);

    assert_eq!(
        groups::prune_paths_from_group(&mut restored, 0, &offline),
        COUNT - 1
    );
    assert_eq!(restored.groups[0].paths, [r"C:\Tools\a.exe"]);
    assert_eq!(restored.custom, restored.groups[0].paths);
    let compact = fit(full, restored.groups[0].paths.len());
    assert_inside(area, compact.into());
    assert_eq!(compact.width, full.width);
    assert!(compact.height < full.height);
    assert!(restored.groups[0].always_on_top && restored.portals[0].always_on_top);
    Ok(())
}

#[test]
fn regroup_search_and_reset_maintenance_state() -> io::Result<()> {
    use litefences::model::rules::disambiguate_labels;

    let mut config =
        config::parse_import_bytes(include_bytes!("../src/model/fixtures/config.json"))?;
    let mut tools = groups::new_group("工具".into());
    tools.rules.push(".exe".into());
    config.groups.push(tools);
    let candidates = [
        ("编辑器".into(), config.groups[0].paths[0].clone()),
        ("编辑器".into(), String::from(r"D:\Apps\a.exe")),
    ];
    assert_eq!(
        groups::apply_all_group_rules(&mut config, 0, &candidates),
        2
    );
    assert!(config.groups[0].paths.is_empty());
    let results: Vec<_> = config.groups[1]
        .paths
        .iter()
        .map(|path| ("编辑器", path.as_str()))
        .collect();
    assert_eq!(
        disambiguate_labels(&results),
        ["编辑器 — Tools", "编辑器 — Apps"]
    );

    let mut cache = IconCache::default();
    for (_, path) in results {
        cache.put(groups::key(path), 1, 2, vec![128; ICON_BYTES]);
    }
    let global = config.clone();
    config.groups[1].opacity = Some(0.55);
    config.portals[0].backdrop = Some(config::BackdropStyle::Mica);
    let mut snapshots = SnapshotStore::default();
    snapshots.capture("归组后".into(), 1, &config);
    let mut history = UndoStack::default();
    history.push(config.clone());
    assert_eq!(groups::reset_appearance_overrides(&mut config), 2);
    assert_eq!(config, global);
    assert!(snapshots.clear());
    assert!(cache.clear());
    assert!(history.undo(&mut config));
    assert_eq!(config.groups[1].opacity, Some(0.55));
    assert_eq!(
        config.portals[0].backdrop,
        Some(config::BackdropStyle::Mica)
    );
    assert!(snapshots.snapshots.is_empty());
    for path in &config.groups[1].paths {
        assert_eq!(cache.get(&groups::key(path), 1, 2), None);
    }
    Ok(())
}

#[test]
fn unusual_windows_paths_and_blank_names_round_trip() -> io::Result<()> {
    use litefences::model::rules;
    let paths = [
        r"\\server\share\doc.pdf",
        r"\\server\share",
        r"C:\",
        "D:",
        "",
    ];
    let mut c = config::Config::default();
    let mut docs = groups::new_group("PDF".into());
    docs.rules = vec![".pdf".into(), "  ".into()];
    c.groups.push(docs);
    let fallback = groups::ensure_fallback(&mut c);
    for path in paths {
        c.items.push(ItemEntry {
            path: path.into(),
            name: "  ".into(),
            icon: None,
        });
    }
    let mut c = config::parse_import_bytes(&serde_json::to_vec(&c)?)?;
    let mut labels = vec![];
    for path in paths {
        let pdf = path.ends_with(".pdf");
        assert_eq!(rules::matches_rules("  ", path, &c.groups[0].rules), pdf);
        assert_eq!(
            groups::destination(&c, fallback, "  ", path),
            if pdf { 0 } else { fallback }
        );
        assert!(!groups::set_item_name(&mut c, path, " \t ".into()));
        labels.push(("  ", path));
    }
    assert_eq!(rules::disambiguate_labels(&labels).len(), paths.len());
    assert_eq!(
        rules::find_typeahead_match(&["文档"], "文", Some(usize::MAX)),
        Some(0)
    );
    Ok(())
}

#[test]
fn stale_group_actions_leave_assignments_intact() {
    let mut c = config::Config::default();
    let id = groups::ensure_fallback(&mut c);
    groups::attach(&mut c, id, "doc.pdf".into());
    c.hidden.push("hidden".into());
    let before = c.clone();
    groups::attach(&mut c, usize::MAX, "hidden".into());
    groups::attach(&mut c, usize::MAX, "doc.pdf".into());
    assert!(!groups::move_to_group(
        &mut c,
        usize::MAX,
        &["doc.pdf".into()]
    ));
    assert_eq!(
        groups::prune_paths_from_group(&mut c, usize::MAX, &["doc.pdf".into()]),
        0
    );
    assert_eq!(c, before);
}

#[test]
fn empty_layout_handles_degenerate_work_areas() {
    for (width, height) in [(0, 0), (-1, 80), (100, -1), (i32::MIN, i32::MIN)] {
        let area = RectI {
            width,
            height,
            ..Default::default()
        };
        let mut c = config::Config::default();
        groups::reset_layout(&mut c, area, 96, &[]);
        assert!(c.groups.is_empty());
        let grid = layout::compute_fence_layout(width, height, 96, Density::Normal, 0, -1, false);
        assert!(grid.tiles.is_empty());
        assert_eq!(grid.max_scroll, 0);
        assert!(layout::auto_place_fences_sized(&[0], area, 96, Density::Normal).is_empty());
        let b = config::FenceBounds {
            width,
            height,
            ..Default::default()
        };
        let fit = layout::fit_bounds_to_items(b, 0, area, 96, Density::Normal);
        assert_eq!(fit, layout::clamp_bounds(b, area, 144, 180));
        let malformed = FenceLayout {
            viewport: area,
            ..Default::default()
        };
        assert!(layout::tiles_in_scrolled_marquee(&malformed, (0, 0), (1, 1)).is_empty());
    }
}

#[test]
fn extreme_coordinates_do_not_wrap() {
    let area = RectI {
        x: i32::MAX - 1,
        y: i32::MAX - 1,
        width: 800,
        height: 600,
    };
    let cards = layout::auto_place_fences_sized(&[0], area, 96, Density::Normal);
    assert_eq!((cards[0].x, cards[0].y), (i32::MAX, i32::MAX));
    let grid = layout::compute_fence_layout(320, 240, 96, Density::Normal, 1, 0, false);
    assert!(layout::tiles_in_scrolled_marquee(&grid, (i32::MIN, i32::MIN), (0, 0)).is_empty());
}
