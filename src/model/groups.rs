use super::{
    config::*,
    layout::{RectI, auto_place_fences},
    rules::matches_rules,
};

pub fn key(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

pub fn new_group(name: String) -> GroupEntry {
    GroupEntry {
        name,
        collapsed: false,
        paths: vec![],
        rules: vec![],
        color: None,
        bounds: None,
    }
}

pub fn prepare(c: &mut Config, area: RectI, dpi: u32) -> usize {
    let fallback = c
        .groups
        .iter()
        .position(|g| g.name == "其它")
        .unwrap_or_else(|| {
            c.groups.push(new_group("其它".into()));
            c.groups.len() - 1
        });
    let mut slots: Vec<_> = c
        .groups
        .iter_mut()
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
                .position(|g| matches_rules(label, path, &g.rules))
        })
        .unwrap_or(fallback)
}

pub fn attach(c: &mut Config, id: usize, path: String) {
    let k = key(&path);
    c.hidden.retain(|p| key(p) != k);
    if !c.custom.iter().any(|p| key(p) == k) {
        c.custom.push(path.clone());
    }
    for group in &mut c.groups {
        group.paths.retain(|p| key(p) != k);
    }
    c.groups[id].paths.push(path);
}

pub fn remove(c: &mut Config, path: &str, desktop: bool) {
    let k = key(path);
    c.items.retain(|i| key(&i.path) != k);
    c.custom.retain(|p| key(p) != k);
    for g in &mut c.groups {
        g.paths.retain(|p| key(p) != k);
    }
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
