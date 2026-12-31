use super::rules::{Item, SortMode, sort_items};
use super::{
    config::*,
    layout::{self, Density, RectI, auto_place_fences, auto_place_fences_sized},
    rules::matches_rules,
};
use std::collections::{HashMap, HashSet};

pub fn has_appearance_overrides(config: &Config) -> bool {
    config
        .groups
        .iter()
        .any(|g| g.opacity.is_some() || g.backdrop.is_some())
        || config
            .portals
            .iter()
            .any(|p| p.opacity.is_some() || p.backdrop.is_some())
}

pub fn reset_appearance_overrides(config: &mut Config) -> usize {
    let groups = config
        .groups
        .iter_mut()
        .map(|g| (&mut g.opacity, &mut g.backdrop));
    let portals = config
        .portals
        .iter_mut()
        .map(|p| (&mut p.opacity, &mut p.backdrop));
    let mut changed = 0;
    for (opacity, backdrop) in groups.chain(portals) {
        if opacity.is_some() || backdrop.is_some() {
            *opacity = None;
            *backdrop = None;
            changed += 1;
        }
    }
    changed
}

pub fn key(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

fn item_mut<'a>(c: &'a mut Config, path: &str) -> Option<&'a mut ItemEntry> {
    let k = key(path);
    c.items.iter_mut().find(|i| key(&i.path) == k)
}

pub fn set_item_name(c: &mut Config, path: &str, new_name: String) -> bool {
    let name = new_name.trim();
    let Some(item) = item_mut(c, path) else {
        return false;
    };
    if name.is_empty() || item.name == name {
        return false;
    }
    item.name = name.into();
    true
}
pub fn set_item_icon(c: &mut Config, path: &str, icon_path: Option<String>) -> bool {
    let Some(item) = item_mut(c, path) else {
        return false;
    };
    let icon = icon_path.filter(|p| !p.trim().is_empty());
    if item.icon == icon {
        return false;
    }
    item.icon = icon;
    true
}
pub fn custom_icon_for<'a>(c: &'a Config, path: &str) -> Option<&'a str> {
    let k = key(path);
    c.items
        .iter()
        .find(|i| key(&i.path) == k)?
        .icon
        .as_deref()
        .filter(|p| !p.trim().is_empty())
}

pub fn new_group(name: String) -> GroupEntry {
    GroupEntry {
        frameless: false,
        fallback: false,
        name,
        always_on_top: false,
        collapsed: false,
        paths: vec![],
        rules: vec![],
        color: None,
        opacity: None,
        backdrop: None,
        bounds: None,
    }
}

pub fn fallback_index(c: &Config) -> Option<usize> {
    c.groups
        .iter()
        .position(|g| !g.frameless && g.fallback)
        .or_else(|| {
            c.groups
                .iter()
                .position(|g| !g.frameless && g.name == "其它")
        })
}

pub fn reset_layout(config: &mut Config, area: RectI, dpi: u32, counts: &[usize]) {
    let counts: Vec<_> = counts
        .iter()
        .enumerate()
        .filter(|(i, _)| !config.groups.get(*i).is_some_and(|g| g.frameless))
        .map(|(_, n)| *n)
        .collect();
    let positions = auto_place_fences_sized(
        &counts,
        area,
        dpi,
        Density::from_str_lossy(&config.settings.density),
    );
    let slots = config
        .groups
        .iter_mut()
        .filter(|g| !g.frameless)
        .map(|g| &mut g.bounds)
        .chain(config.portals.iter_mut().map(|p| &mut p.bounds));
    for (slot, bounds) in slots.zip(positions) {
        *slot = Some(bounds);
    }
}

pub fn ensure_fallback(c: &mut Config) -> usize {
    fallback_index(c).unwrap_or_else(|| {
        c.groups.push(new_group("其它".into()));
        c.groups.len() - 1
    })
}

pub fn prepare(c: &mut Config, area: RectI, dpi: u32) -> usize {
    remove_empty_icons(c);
    for g in c.groups.iter_mut().filter(|g| g.frameless) {
        g.collapsed = false;
        g.bounds.get_or_insert_with(|| {
            layout::frameless_icon_bounds(
                area.x,
                area.y,
                area,
                dpi,
                Density::from_str_lossy(&c.settings.density),
            )
        });
    }
    let fallback = ensure_fallback(c);
    let mut slots: Vec<_> = c
        .groups
        .iter_mut()
        .filter(|g| !g.frameless)
        .map(|g| &mut g.bounds)
        .chain(c.portals.iter_mut().map(|p| &mut p.bounds))
        .collect();
    let mut occupied: Vec<RectI> = slots.iter().filter_map(|b| b.map(Into::into)).collect();
    if occupied.len() != slots.len() {
        let mut choices = auto_place_fences(slots.len(), area, dpi);
        for slot in &mut slots {
            if slot.is_none() && !choices.is_empty() {
                let i = choices
                    .iter()
                    .position(|&b| !occupied.iter().any(|r| r.intersects(b.into())))
                    .unwrap_or_else(|| {
                        choices
                            .iter()
                            .position(|b| !occupied.iter().any(|r| r.x == b.x && r.y == b.y))
                            .unwrap_or(0)
                    });
                let b = choices.remove(i);
                occupied.push(b.into());
                **slot = Some(b);
            }
        }
    }
    fallback
}

pub fn destination(c: &Config, fallback: usize, label: &str, path: &str) -> usize {
    let k = key(path);
    c.groups
        .iter()
        .position(|g| g.paths.iter().any(|p| key(p) == k))
        .or_else(|| {
            c.groups
                .iter()
                .position(|g| !g.frameless && matches_rules(label, path, &g.rules))
        })
        .unwrap_or(fallback)
}

/// 将可见项目按分组顺序归组，保留所有非兜底分组的手动分配。
pub fn apply_all_group_rules(
    config: &mut Config,
    fallback_idx: usize,
    candidates: &[(String, String)],
) -> usize {
    if config.groups.get(fallback_idx).is_none_or(|g| g.frameless) {
        return 0;
    }
    let protected: HashSet<_> = config
        .groups
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != fallback_idx)
        .flat_map(|(_, group)| &group.paths)
        .chain(&config.hidden)
        .map(|path| key(path))
        .collect();
    let mut moved = HashSet::new();
    for (name, path) in candidates {
        let k = key(path);
        if path.is_empty() || protected.contains(&k) || moved.contains(&k) {
            continue;
        }
        if let Some((_, group)) = config.groups.iter_mut().enumerate().find(|(i, group)| {
            *i != fallback_idx
                && !group.frameless
                && !group.rules.is_empty()
                && matches_rules(name, path, &group.rules)
        }) {
            group.paths.push(path.clone());
            moved.insert(k);
        }
    }
    if !moved.is_empty()
        && let Some(group) = config.groups.get_mut(fallback_idx)
    {
        group.paths.retain(|p| !moved.contains(&key(p)));
    }
    moved.len()
}

#[test]
fn apply_all_group_rules_routes_once_in_group_order() {
    let mut c = Config::default();
    let mut other = new_group("其它".into());
    other.rules.push(".pdf".into());
    other.paths = vec![r"C:\A.pdf".into(), "keep.txt".into(), "absent.pdf".into()];
    let mut docs = new_group("文档".into());
    docs.rules.push(".pdf".into());
    let mut work = new_group("工作".into());
    work.rules.push("会议".into());
    c.groups = vec![other, docs, work];
    let candidates = [
        ("会议".into(), "c:/a.PDF".into()),
        ("重复".into(), r"C:\A.pdf".into()),
        ("会议记录".into(), "notes.txt".into()),
        ("保留".into(), "keep.txt".into()),
    ];
    assert_eq!(apply_all_group_rules(&mut c, 0, &candidates), 2);
    assert_eq!(c.groups[0].paths, ["keep.txt", "absent.pdf"]);
    assert_eq!(c.groups[1].paths, ["c:/a.PDF"]);
    assert_eq!(c.groups[2].paths, ["notes.txt"]);
    let after = c.clone();
    assert_eq!(apply_all_group_rules(&mut c, 0, &candidates), 0);
    assert_eq!(c, after);
}

#[test]
fn apply_all_group_rules_preserves_manual_and_hidden_items() {
    let mut c = Config::default();
    let mut docs = new_group("文档".into());
    docs.rules.push(".pdf".into());
    let mut pinned = new_group("收藏".into());
    pinned.paths.push(r"D:\Manual.pdf".into());
    c.groups = vec![docs, new_group("其它".into()), pinned];
    c.hidden.push("hidden.pdf".into());
    let candidates = [
        ("手动".into(), "d:/manual.PDF".into()),
        ("隐藏".into(), "hidden.pdf".into()),
    ];
    let before = c.clone();
    assert_eq!(apply_all_group_rules(&mut c, 1, &candidates), 0);
    assert_eq!(apply_all_group_rules(&mut c, 1, &[]), 0);
    assert_eq!(
        apply_all_group_rules(&mut c, 99, &[("新".into(), "new.pdf".into())]),
        0
    );
    assert_eq!(c, before);
}

fn remove_empty_icons(c: &mut Config) {
    c.groups.retain(|g| !g.frameless || !g.paths.is_empty());
}

pub fn attach(c: &mut Config, id: usize, path: String) {
    attach_files(c, id, &[path]);
}

pub fn attach_files(c: &mut Config, id: usize, paths: &[String]) {
    if c.groups.get(id).is_none_or(|g| g.frameless) {
        return;
    }
    for path in paths {
        let k = key(path);
        c.hidden.retain(|p| key(p) != k);
        if !c.custom.iter().any(|p| key(p) == k) {
            c.custom.push(path.clone());
        }
    }
    move_to_group(c, id, paths);
}

/// 按窗口报告的失效路径清理，包括由规则归组、没有手动分配记录的项目。
/// 同一路径在多个配置列表中只计一次。
pub fn prune_paths_from_group(
    config: &mut Config,
    group_idx: usize,
    offline_paths: &[String],
) -> usize {
    if group_idx >= config.groups.len() || offline_paths.is_empty() {
        return 0;
    }
    let mut offline: HashSet<_> = offline_paths.iter().map(|p| key(p)).collect();
    for (idx, group) in config.groups.iter().enumerate() {
        if idx != group_idx {
            for path in &group.paths {
                offline.remove(&key(path));
            }
        }
    }
    let mut removed = HashSet::new();
    let mut keep = |path: &str| {
        let k = key(path);
        if offline.contains(&k) {
            removed.insert(k);
            false
        } else {
            true
        }
    };
    config.custom.retain(|p| keep(p));
    config.items.retain(|item| keep(&item.path));
    if let Some(group) = config.groups.get_mut(group_idx) {
        group.paths.retain(|p| keep(p));
    }
    remove_empty_icons(config);
    removed.len()
}

pub fn remove(c: &mut Config, path: &str, desktop: bool) {
    let k = key(path);
    c.items.retain(|i| key(&i.path) != k);
    c.custom.retain(|p| key(p) != k);
    for g in &mut c.groups {
        g.paths.retain(|p| key(p) != k);
    }
    remove_empty_icons(c);
    if desktop && !c.hidden.iter().any(|p| key(p) == k) {
        c.hidden.push(path.into());
    }
}

#[test]
fn manual_assignment_and_remove() {
    let mut c = Config::default();
    let mut pdf = new_group("文档".into());
    pdf.rules.push(".pdf".into());
    c.groups.push(pdf);
    let area = RectI {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let other = prepare(&mut c, area, 96);
    assert_ne!(c.groups[0].bounds, c.groups[other].bounds);
    let path = "C:/a.pdf";
    assert_eq!(destination(&c, other, "a", path), 0);
    attach(&mut c, other, path.into());
    attach(&mut c, other, r"c:\A.pdf".into());
    assert_eq!(destination(&c, other, "a", path), other);
    assert_eq!(c.custom.len(), 1);
    remove(&mut c, path, true);
    assert!(c.custom.is_empty() && c.groups[other].paths.is_empty());
    assert_eq!(c.hidden, [path]);
    attach(&mut c, 0, path.into());
    assert!(c.hidden.is_empty());
}

#[test]
fn legacy_placement_preserves_existing_bounds_and_portals() {
    let mut c: Config = serde_json::from_str(include_str!("fixtures/config.json")).unwrap();
    let fixed = super::config::FenceBounds {
        x: -800,
        y: 100,
        width: 300,
        height: 250,
    };
    c.groups[0].bounds = Some(fixed);
    let area = RectI {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let other = prepare(&mut c, area, 144);
    assert_eq!(c.groups[0].bounds, Some(fixed));
    assert!(c.portals[0].bounds.is_some());
    assert_ne!(c.portals[0].bounds, c.groups[other].bounds);
    let first = c.clone();
    assert_eq!(prepare(&mut c, area, 144), other);
    assert_eq!(first, c);
}

pub fn group_accent_color(key: Option<&str>) -> Option<(u8, u8, u8)> {
    Some(match key? {
        "blue" => (0, 120, 212),
        "green" => (16, 153, 98),
        "amber" => (230, 151, 24),
        "coral" => (234, 93, 87),
        "purple" => (135, 100, 219),
        "cyan" => (0, 167, 190),
        _ => return None,
    })
}

pub fn detach_to_desktop(
    c: &mut Config,
    source: usize,
    paths: &[String],
    (x, y): (i32, i32),
    (area, dpi): (RectI, u32),
) -> bool {
    if c.settings.locked
        || source >= c.groups.len()
        || paths.is_empty()
        || paths.iter().any(String::is_empty)
    {
        return false;
    }
    let density = Density::from_str_lossy(&c.settings.density);
    let first = layout::frameless_icon_bounds(x, y, area, dpi, density);
    if let [path] = paths
        && let Some(group) = c.groups.get_mut(source)
        && group.frameless
        && matches!(group.paths.as_slice(), [only] if key(only) == key(path))
    {
        group.bounds = Some(first);
        return true;
    }

    let mut pending = HashSet::new();
    let paths: Vec<_> = paths.iter().filter(|p| pending.insert(key(p))).collect();
    for group in &mut c.groups {
        group.paths.retain(|p| !pending.contains(&key(p)));
    }
    remove_empty_icons(c);
    // 靠近右边缘时整排左移，超出工作区宽度后换行。
    let step = first.width.max(1);
    let cols = (area.width / step).max(1) as usize;
    let rows = paths.len().div_ceil(cols);
    let span = step.saturating_mul(paths.len().min(cols) as i32);
    let start_x = first.x.min(area.right().saturating_sub(span)).max(area.x);
    let start_y = first
        .y
        .min(
            area.bottom()
                .saturating_sub(first.height.saturating_mul(rows as i32)),
        )
        .max(area.y);
    for (idx, path) in paths.into_iter().enumerate() {
        let base = c
            .items
            .iter()
            .find(|item| key(&item.path) == key(path))
            .map(label)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| path.rsplit(['/', '\\']).next().unwrap_or(path));
        let mut name = base.to_owned();
        let mut suffix = 2;
        while c.groups.iter().any(|g| key(&g.name) == key(&name)) {
            name = format!("{base} ({suffix})");
            suffix += 1;
        }
        let mut group = new_group(name);
        group.frameless = true;
        group.paths.push(path.clone());
        let cx = start_x
            .saturating_add((idx % cols) as i32 * step)
            .saturating_add(first.width / 2);
        let cy = start_y
            .saturating_add(((idx / cols) as i32).saturating_mul(first.height))
            .saturating_add(first.height / 2);
        group.bounds = Some(layout::frameless_icon_bounds(cx, cy, area, dpi, density));
        c.groups.push(group);
    }
    true
}

#[test]
fn detach_preserves_label_and_clamps_to_drop_monitor() {
    let mut c = Config::default();
    let path = "C:/a.txt".to_owned();
    let mut source = new_group("资料".into());
    source.paths = vec![path.clone(), "C:/b.txt".into()];
    c.groups = vec![source];
    c.items.push(ItemEntry {
        path: path.clone(),
        name: "资料".into(),
        icon: None,
    });
    let area = RectI {
        x: -1600,
        y: 0,
        width: 1600,
        height: 900,
    };
    let paths = [path];
    c.settings.locked = true;
    assert!(!detach_to_desktop(
        &mut c,
        0,
        &paths,
        (-1, 899),
        (area, 144)
    ));
    c.settings.locked = false;
    assert!(!detach_to_desktop(&mut c, 0, &[], (-1, 899), (area, 144)));
    assert!(detach_to_desktop(&mut c, 0, &paths, (-1, 899), (area, 144)));
    let [from, to] = c.groups.as_slice() else {
        panic!("应有两个分组")
    };
    assert_eq!(from.paths, ["C:/b.txt"]);
    assert_eq!(to.paths, paths);
    assert!(to.frameless);
    assert_eq!(to.name, "资料 (2)");
    let Some(bounds) = to.bounds else {
        panic!("缺少位置")
    };
    assert_eq!(
        (bounds.x + bounds.width, bounds.y + bounds.height),
        (0, 900)
    );
    assert!(detach_to_desktop(
        &mut c,
        0,
        &["C:/b.txt".into(), "C:/c.txt".into()],
        (-800, 450),
        (area, 96)
    ));
    assert_eq!(c.groups.len(), 4);
    assert!(c.groups[2].frameless && c.groups[3].frameless);
    let Some(b) = c.groups[2].bounds else {
        panic!("缺少位置")
    };
    assert_eq!((b.x + b.width / 2, b.y + b.height / 2), (-800, 450));
    assert_eq!(c.groups[3].bounds.unwrap().x, b.x + b.width);
}

#[test]
fn moving_a_desktop_icon_reuses_its_group_until_reattached() {
    let mut c = Config::default();
    let area = RectI {
        x: -1600,
        y: 0,
        width: 1600,
        height: 900,
    };
    let paths = ["C:/a.txt".to_owned()];
    let target = ensure_fallback(&mut c);
    assert!(detach_to_desktop(
        &mut c,
        target,
        &paths,
        (-800, 450),
        (area, 96)
    ));
    let name = c.groups[1].name.clone();
    assert!(detach_to_desktop(
        &mut c,
        1,
        &paths,
        (-400, 300),
        (area, 96)
    ));
    assert_eq!(c.groups.len(), 2);
    assert_eq!(c.groups[1].name, name);
    let moved = c.groups[1].bounds.unwrap();
    assert_eq!(
        (moved.x + moved.width / 2, moved.y + moved.height / 2),
        (-400, 300)
    );
    reset_layout(&mut c, area, 96, &[0, 1]);
    assert_eq!(c.groups[1].bounds, Some(moved));
    assert!(move_to_group(&mut c, target, &paths));
    assert_eq!(c.groups.len(), 1);
    assert_eq!(c.groups[0].paths, paths);
}

#[test]
fn desktop_icons_are_neither_fallback_nor_rule_targets() {
    let mut c = Config::default();
    let mut icon = new_group("其它".into());
    icon.fallback = true;
    icon.frameless = true;
    icon.paths.push("a.txt".into());
    icon.rules.push(".txt".into());
    c.groups.push(icon);
    let fallback = ensure_fallback(&mut c);
    assert_eq!(fallback, 1);
    assert_eq!(destination(&c, fallback, "b", "b.txt"), fallback);
    let mut docs = new_group("文档".into());
    docs.rules.push(".txt".into());
    c.groups.push(docs);
    assert_eq!(
        apply_all_group_rules(
            &mut c,
            fallback,
            &[("a".into(), "a.txt".into()), ("b".into(), "b.txt".into())]
        ),
        1
    );
    assert_eq!(c.groups[0].paths, ["a.txt"]);
    assert_eq!(c.groups[2].paths, ["b.txt"]);
}

#[test]
fn desktop_cleanup_preserves_batch_drop_target() {
    let mut c = Config::default();
    let area = RectI {
        x: 0,
        y: 0,
        width: 400,
        height: 300,
    };
    let paths = ["a".into(), "b".into(), "c".into(), "d".into()];
    c.groups.push(new_group("来源".into()));
    assert!(detach_to_desktop(&mut c, 0, &paths, (399, 299), (area, 96)));
    assert_eq!(c.groups.len(), 5);
    for pair in c.groups[1..].windows(2) {
        assert!(!RectI::from(pair[0].bounds.unwrap()).intersects(pair[1].bounds.unwrap().into()));
    }
    let target = ensure_fallback(&mut c);
    attach_files(&mut c, target, &paths[..2]);
    assert_eq!(c.groups.len(), 4);
    assert_eq!(c.groups[3].paths, ["a", "b"]);
    remove(&mut c, "c", true);
    assert_eq!(prune_paths_from_group(&mut c, 1, &["d".into()]), 1);
    assert_eq!(c.groups.len(), 2);
    assert_eq!(c.hidden, ["c"]);
}

pub fn move_to_group(c: &mut Config, target: usize, paths: &[String]) -> bool {
    if c.groups.get(target).is_none_or(|g| g.frameless) {
        return false;
    }
    let mut pending: HashSet<_> = paths
        .iter()
        .filter(|p| !p.is_empty())
        .map(|p| key(p))
        .collect();
    let mut changed = false;
    for (i, g) in c.groups.iter_mut().enumerate() {
        let before = g.paths.len();
        let mut seen = HashSet::new();
        g.paths
            .retain(|p| !pending.contains(&key(p)) || (i == target && seen.insert(key(p))));
        changed |= before != g.paths.len();
    }
    let Some(group) = c.groups.get_mut(target) else {
        return false;
    };
    let dest = &mut group.paths;
    for p in dest.iter() {
        pending.remove(&key(p));
    }
    for p in paths {
        if pending.remove(&key(p)) {
            dest.push(p.clone());
            changed = true;
        }
    }
    remove_empty_icons(c);
    changed
}

fn label(item: &ItemEntry) -> &str {
    if item.name.is_empty() {
        item.path.rsplit(['/', '\\']).next().unwrap_or_default()
    } else {
        &item.name
    }
}
// 只改写本组占用的槽位，保留其它组和自定义图标。
fn edit_order(c: &mut Config, id: usize, edit: impl FnOnce(&mut Vec<ItemEntry>)) {
    let fallback = fallback_index(c).unwrap_or(usize::MAX);
    let slots: Vec<_> = c
        .items
        .iter()
        .enumerate()
        .filter(|(_, e)| destination(c, fallback, label(e), &e.path) == id)
        .map(|(i, _)| i)
        .collect();
    let mut rows = slots
        .iter()
        .filter_map(|&i| c.items.get(i).cloned())
        .collect();
    edit(&mut rows);
    for (i, row) in slots.into_iter().zip(rows) {
        if let Some(item) = c.items.get_mut(i) {
            *item = row;
        }
    }
}

pub fn reorder_in_group(c: &mut Config, id: usize, paths: &[String], target_path: &str) -> bool {
    if id >= c.groups.len() {
        return false;
    }
    let moved: HashSet<_> = paths.iter().map(|p| key(p)).collect();
    let target = key(target_path);
    if moved.contains(&target) {
        return false;
    }
    let mut changed = false;
    edit_order(c, id, |rows| {
        let (block, mut rest): (Vec<_>, Vec<_>) = rows
            .iter()
            .cloned()
            .partition(|e| moved.contains(&key(&e.path)));
        if let Some(pos) = rest.iter().position(|e| key(&e.path) == target) {
            rest.splice(pos..pos, block);
            changed = rest != *rows;
            *rows = rest;
        }
    });
    changed
}

pub fn sort_group_items(c: &mut Config, id: usize, mode: SortMode) -> bool {
    if id >= c.groups.len() {
        return false;
    }
    let usage: HashMap<_, _> = c.usage.iter().map(|(p, u)| (key(p), *u)).collect();
    let mut changed = false;
    edit_order(c, id, |rows| {
        let mut items: Vec<_> = rows
            .iter()
            .map(|e| {
                let u = usage.get(&key(&e.path)).copied().unwrap_or_default();
                Item {
                    name: label(e),
                    path: &e.path,
                    count: u.count,
                    last_used: u.last_used,
                    is_folder: false,
                }
            })
            .collect();
        sort_items(&mut items, mode);
        let rank: HashMap<_, _> = items
            .iter()
            .enumerate()
            .map(|(i, e)| (e.path.to_owned(), i))
            .collect();
        changed = rows.iter().zip(items).any(|(a, b)| a.path != b.path);
        rows.sort_by_key(|e| rank.get(&e.path).copied().unwrap_or(usize::MAX));
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Config {
        let mut c = Config {
            groups: vec![new_group("其它".into()), new_group("固定".into())],
            ..Default::default()
        };
        c.groups[1].paths.push("X".into());
        for p in ["z.a", "x", "a.c", "b.b"] {
            c.items.push(ItemEntry {
                path: p.into(),
                name: String::new(),
                icon: Some(p.into()),
            });
        }
        c
    }
    #[test]
    fn reset_counts_each_fence_once_and_preserves_other_settings() {
        let mut c = parse_import_bytes(include_bytes!("fixtures/config.json")).unwrap();
        c.groups.push(new_group("未修改".into()));
        let original = c.clone();
        c.groups[0].opacity = Some(0.75);
        c.groups[0].backdrop = Some(BackdropStyle::Mica);
        c.portals[0].opacity = Some(0.55);
        assert!(has_appearance_overrides(&c));
        assert_eq!(reset_appearance_overrides(&mut c), 2);
        assert_eq!(c, original);
        assert!(!has_appearance_overrides(&c));
        assert_eq!(reset_appearance_overrides(&mut c), 0);
    }

    #[test]
    fn portal_backdrop_alone_enables_reset() {
        let mut c = parse_import_bytes(include_bytes!("fixtures/config.json")).unwrap();
        c.groups.clear();
        c.portals[0].backdrop = Some(BackdropStyle::MicaAlt);
        assert!(has_appearance_overrides(&c));
        assert_eq!(reset_appearance_overrides(&mut c), 1);
        assert_eq!(c.portals[0].backdrop, None);
    }

    fn order(c: &Config) -> Vec<&str> {
        c.items.iter().map(|e| e.icon.as_deref().unwrap()).collect()
    }
    #[test]
    fn prune_offline_counts_distinct_paths_and_preserves_other_groups() {
        let mut c = sample();
        attach(&mut c, 0, "C:/Lost".into());
        c.items[0].path = "c:/lost".into();
        c.custom.extend(["a.c".into(), "x".into(), "b.b".into()]);
        let offline = [r"c:\LOST", "C:/lost", "a.c", "missing", "x"].map(String::from);
        assert_eq!(prune_paths_from_group(&mut c, 0, &offline), 2);
        assert_eq!(c.custom, ["x", "b.b"]);
        assert_eq!(order(&c), ["x", "b.b"]);
        assert!(c.groups[0].paths.is_empty());
        assert_eq!(c.groups[1].paths, ["X"]);
        assert_eq!(prune_paths_from_group(&mut c, 0, &offline), 0);
    }

    #[test]
    fn prune_offline_ignores_invalid_group_and_empty_input() {
        let mut c = sample();
        let before = c.clone();
        assert_eq!(prune_paths_from_group(&mut c, 2, &["z.a".into()]), 0);
        assert_eq!(prune_paths_from_group(&mut c, 0, &[]), 0);
        assert_eq!(c, before);
    }

    #[test]
    fn set_item_name_normalizes_and_skips_noops() {
        let mut c = sample();
        assert!(set_item_name(&mut c, "A.C", " 文件 ".into()));
        assert!(!set_item_name(&mut c, "a.c", "文件".into()));
        assert!(!set_item_name(&mut c, "a.c", " ".into()));
        assert!(!set_item_name(&mut c, "missing", "x".into()));
        assert_eq!(item_mut(&mut c, "a.c").unwrap().name, "文件");
    }
    #[test]
    fn set_item_icon_and_reset() {
        let mut c = sample();
        c.items[0].path = "C:/Test".into();
        assert!(set_item_icon(&mut c, r"c:\test", Some("new.ico".into())));
        assert_eq!(custom_icon_for(&c, "C:/TEST"), Some("new.ico"));
        assert!(!set_item_icon(&mut c, "C:/Test", Some("new.ico".into())));
        assert!(set_item_icon(&mut c, "C:/Test", None));
        assert_eq!(custom_icon_for(&c, "C:/Test"), None);
        assert!(!set_item_icon(&mut c, "missing", Some("a.ico".into())));
    }
    #[test]
    fn reorder_in_group_preserves_slots() {
        let mut c = sample();
        assert!(reorder_in_group(
            &mut c,
            0,
            &["B.b".into(), "a.c".into()],
            "Z.a"
        ));
        assert_eq!(order(&c), ["a.c", "x", "b.b", "z.a"]);
        for t in ["a.c", "x", "missing"] {
            assert!(!reorder_in_group(&mut c, 0, &["a.c".into()], t));
        }
    }
    #[test]
    fn move_to_group_unique() {
        let mut c = sample();
        let paths = ["x".into(), "X".into(), "z.a".into()];
        assert!(move_to_group(&mut c, 0, &paths));
        assert!(c.groups[1].paths.is_empty());
        assert_eq!(c.groups[0].paths, ["x", "z.a"]);
        assert!(!move_to_group(&mut c, 0, &paths));
        assert!(!move_to_group(&mut c, 8, &paths));
    }
    #[test]
    fn sort_group_items_modes() {
        let mut c = sample();
        assert!(sort_group_items(&mut c, 0, SortMode::Name));
        assert_eq!(order(&c), ["a.c", "x", "b.b", "z.a"]);
        assert!(sort_group_items(&mut c, 0, SortMode::Extension));
        assert_eq!(order(&c), ["z.a", "x", "b.b", "a.c"]);
        for (p, count, last_used) in [("Z.a", 1, 9), ("a.c", 2, 3), ("b.b", 2, 4)] {
            c.usage.insert(p.into(), UsageEntry { count, last_used });
        }
        assert!(sort_group_items(&mut c, 0, SortMode::Usage));
        assert_eq!(order(&c), ["b.b", "x", "a.c", "z.a"]);
        assert!(!sort_group_items(&mut c, 0, SortMode::Usage));
    }
    #[test]
    fn group_accent_color_palette() {
        let colors: HashSet<_> = ["blue", "green", "amber", "coral", "purple", "cyan"]
            .into_iter()
            .filter_map(|k| group_accent_color(Some(k)))
            .collect();
        assert_eq!(colors.len(), 6);
        assert_eq!(group_accent_color(None), None);
        assert_eq!(group_accent_color(Some("unknown")), None);
    }
}

#[test]
fn undo_redo_manual_move_over_rule() {
    let mut c = Config::default();
    let mut docs = new_group("文档".into());
    docs.rules.push(".pdf".into());
    c.groups = vec![docs, new_group("收藏".into()), new_group("其它".into())];
    let mut history = crate::model::undo::UndoStack::default();
    let group = |c: &Config| destination(c, 2, "报告", "报告.PDF");
    assert_eq!(group(&c), 0);
    for target in [1, 2] {
        history.push(c.clone());
        assert!(move_to_group(&mut c, target, &["报告.PDF".into()]));
        assert_eq!(group(&c), target);
    }
    for target in [1, 0] {
        assert!(history.undo(&mut c));
        assert_eq!(group(&c), target);
    }
    assert!(c.groups.iter().all(|g| g.paths.is_empty()));
    for target in [1, 2] {
        assert!(history.redo(&mut c));
        assert_eq!(group(&c), target);
        assert_eq!(destination(&c, 2, "新文件", "新文件.pdf"), 0);
    }
}
#[test]
fn renamed_fallback_and_rule_membership() {
    let mut c = Config::default();
    let mut other = new_group("未分类".into());
    other.fallback = true;
    other.paths.push("会议.pdf".into());
    let mut docs = new_group("文档".into());
    docs.rules.push(".pdf".into());
    c.groups = vec![docs, other];
    for path in ["b.pdf", "会议.pdf", "a.pdf"] {
        c.items.push(ItemEntry {
            path: path.into(),
            name: String::new(),
            icon: None,
        });
    }
    let mut c: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(
        prepare(
            &mut c,
            RectI {
                x: 0,
                y: 0,
                width: 1280,
                height: 720
            },
            96
        ),
        1
    );
    assert_eq!(c.groups.len(), 2);
    assert!(reorder_in_group(&mut c, 0, &["a.pdf".into()], "b.pdf"));
    assert_eq!(c.items[1].path, "会议.pdf");
    assert!(!reorder_in_group(&mut c, 0, &["会议.pdf".into()], "a.pdf"));
}

pub fn restore_hidden_item(config: &mut Config, path: &str) -> bool {
    let target = key(path);
    let before = config.hidden.len();
    config.hidden.retain(|p| key(p) != target);
    before != config.hidden.len()
}

pub fn restore_all_hidden(config: &mut Config) -> usize {
    let count = config.hidden.len();
    config.hidden.clear();
    count
}

#[test]
fn restore_hidden_item_matches_windows_paths() {
    let mut c = Config {
        hidden: vec!["C:/A".into(), "B".into()],
        ..Config::default()
    };
    assert!(restore_hidden_item(&mut c, r"c:\a"));
    assert_eq!(c.hidden, ["B"]);
    assert!(!restore_hidden_item(&mut c, "C:/A"));
}

#[test]
fn restore_hidden_all_counts_changes() {
    let mut c = Config {
        hidden: vec!["A".into(), "B".into()],
        ..Config::default()
    };
    assert_eq!(restore_all_hidden(&mut c), 2);
    assert!(c.hidden.is_empty());
    assert_eq!(restore_all_hidden(&mut c), 0);
}
