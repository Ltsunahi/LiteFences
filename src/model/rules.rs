use std::{cmp::Reverse, collections::HashMap, rc::Rc, sync::LazyLock};

fn extension(path: &str) -> &str {
    let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
    file.rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map_or("", |(_, ext)| ext)
}

pub fn matches_rules(name: &str, path: &str, rules: &[String]) -> bool {
    let name = name.to_lowercase();
    rules.iter().any(|rule| {
        let rule = rule.trim();
        if let Some(ext) = rule.strip_prefix('.') {
            !ext.is_empty() && extension(path).eq_ignore_ascii_case(ext)
        } else {
            !rule.is_empty() && name.contains(&rule.to_lowercase())
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortMode {
    FolderFirst,
    Name,
    Usage,
    Extension,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Item<'a> {
    pub name: &'a str,
    pub path: &'a str,
    pub is_folder: bool,
    pub count: u32,
    pub last_used: u64,
}

pub fn sort_items(items: &mut [Item<'_>], mode: SortMode) {
    items.sort_by_cached_key(|item| {
        let folder = mode == SortMode::FolderFirst && !item.is_folder;
        let usage = if mode == SortMode::Usage {
            (item.count, item.last_used)
        } else {
            (0, 0)
        };
        let ext = if mode == SortMode::Extension {
            extension(item.path)
        } else {
            ""
        };
        (
            folder,
            Reverse(usage),
            ext.to_lowercase(),
            item.name.to_lowercase(),
        )
    });
}

static PINYIN: LazyLock<HashMap<char, &'static str>> = LazyLock::new(|| {
    include_str!("pinyin_data.txt")
        .lines()
        .filter_map(|line| {
            let (han, readings) = line.split_once('\t')?;
            Some((han.chars().next()?, readings))
        })
        .collect()
});

/// 每个字符只保存可选读音，避免多音字组合数指数增长。
pub struct SearchKey {
    name: String,
    ext: String,
    group: Option<Rc<SearchKey>>,
    acronym: String,
    syllables: Vec<&'static str>,
}
impl SearchKey {
    pub fn new(name: &str, path: &str) -> Self {
        let mut acronym = String::new();
        let mut prev = None::<char>;
        let mut syllables = vec![];
        for ch in name.chars() {
            if ch.is_ascii_alphanumeric()
                && (prev.is_none_or(|p| !p.is_ascii_alphanumeric())
                    || ch.is_ascii_uppercase() && prev.is_some_and(|p| p.is_ascii_lowercase()))
            {
                acronym.push(ch.to_ascii_lowercase());
            }
            prev = Some(ch);
            if !ch.is_ascii()
                && let Some(&readings) = PINYIN.get(&ch)
            {
                syllables.push(readings)
            }
        }
        Self {
            name: name.to_lowercase(),
            ext: extension(path).to_lowercase(),
            group: None,
            acronym,
            syllables,
        }
    }
    pub fn with_group(mut self, group: Rc<SearchKey>) -> Self {
        self.group = Some(group);
        self
    }
    pub fn matches(&self, query: &str) -> bool {
        self.matches_normalized(&query.trim().to_lowercase())
    }
    fn matches_normalized(&self, q: &str) -> bool {
        if let Some(ext) = q.strip_prefix('.') {
            return !ext.is_empty() && self.ext == ext;
        }
        self.name.contains(q)
            || self.acronym.contains(q)
            || (!self.syllables.is_empty()
                && q.is_ascii()
                && (self.phonetic(q, false) || self.phonetic(q, true)))
    }
    fn phonetic(&self, q: &str, initials: bool) -> bool {
        // 仅保留能延续到下一个汉字的查询前缀长度。
        let mut active = Vec::<usize>::new();
        let mut next = Vec::new();
        for readings in &self.syllables {
            next.clear();
            for word in readings.split(',').filter(|s| !s.is_empty()) {
                let word = if initials {
                    word.get(..1).unwrap_or(word)
                } else {
                    word
                };
                if word.contains(q) {
                    return true;
                }
                for &n in &active {
                    let Some(rest) = q.get(n..) else { continue };
                    if word.starts_with(rest) {
                        return true;
                    }
                    if rest.starts_with(word) {
                        next.push(n + word.len());
                    }
                }
                for n in 1..=word.len().min(q.len()) {
                    if q.get(..n).is_some_and(|prefix| word.ends_with(prefix)) {
                        next.push(n)
                    }
                }
            }
            next.sort_unstable();
            next.dedup();
            std::mem::swap(&mut active, &mut next);
        }
        false
    }
}

/// 按显示顺序查找，单字符在同一优先级内循环。
pub fn find_typeahead_match(labels: &[&str], query: &str, current: Option<usize>) -> Option<usize> {
    if query.is_empty() {
        return None;
    }
    let q = query.to_lowercase();
    let current = current.filter(|&i| i < labels.len() && query.chars().count() == 1);
    let rank = |label: &str| {
        let key = SearchKey::new(label, label);
        let initials = q.is_ascii()
            && q.len() <= key.syllables.len()
            && q.bytes().zip(&key.syllables).all(|(initial, readings)| {
                readings
                    .split(',')
                    .any(|word| word.as_bytes().first() == Some(&initial))
            });
        if key.name.starts_with(&q) || initials {
            Some(0)
        } else if key.name.contains(&q) || key.matches_normalized(&q) {
            Some(1)
        } else {
            None
        }
    };
    let active = current
        .and_then(|i| labels.get(i))
        .and_then(|label| rank(label));
    labels
        .iter()
        .enumerate()
        .filter_map(|(i, label)| {
            let priority = rank(label)?;
            let wrapped = active == Some(priority) && current.is_some_and(|index| i <= index);
            Some((priority, wrapped, i))
        })
        .min()
        .map(|(_, _, i)| i)
}

/// 仅给可见的同名项追加父目录。盘符根目录保留盘符，无父目录时保留原名。
pub fn disambiguate_labels(items: &[(&str, &str)]) -> Vec<String> {
    let mut counts = HashMap::new();
    for &(name, _) in items {
        *counts.entry(name.to_lowercase()).or_insert(0) += 1;
    }
    items
        .iter()
        .map(|&(name, path)| {
            if counts
                .get(&name.to_lowercase())
                .copied()
                .unwrap_or_default()
                > 1
                && let Some((parent, _)) = path.rsplit_once(['/', '\\'])
                && let Some(folder) = parent.rsplit(['/', '\\']).find(|s| !s.is_empty())
            {
                return format!("{name} — {folder}");
            }
            name.to_owned()
        })
        .collect()
}

pub fn quick_matches<'a>(
    query: &str,
    entries: impl Iterator<Item = (&'a SearchKey, (u32, u64))>,
) -> Vec<usize> {
    ranked_search(query, entries, 8)
}

/// 空查询按次数、最近使用时间和名称排序，有关键词时优先精确名、前缀和子串。
pub fn ranked_search<'a>(
    query: &str,
    entries: impl Iterator<Item = (&'a SearchKey, (u32, u64))>,
    limit: usize,
) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        let mut hits: Vec<_> = entries
            .enumerate()
            .map(|(i, (key, usage))| (Reverse(usage), &key.name, i))
            .collect();
        hits.sort_unstable();
        return hits.into_iter().take(limit).map(|(_, _, i)| i).collect();
    }
    let mut hits: Vec<_> = entries
        .enumerate()
        .filter_map(|(i, (key, usage))| {
            let rank = if key.name == q {
                4
            } else if key.name.starts_with(&q) {
                3
            } else if key.name.contains(&q) {
                2
            } else if key.matches_normalized(&q) {
                1
            } else if key.group.as_ref()?.matches_normalized(&q) {
                0
            } else {
                return None;
            };
            Some((Reverse((rank, usage)), i))
        })
        .collect();
    hits.sort_unstable();
    hits.into_iter().take(limit).map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unique_labels_stay_clean() {
        assert_eq!(
            disambiguate_labels(&[("one", "a/one"), ("two", "b/two")]),
            ["one", "two"]
        );
    }

    #[test]
    fn duplicate_labels_use_parent_folders() {
        assert_eq!(
            disambiguate_labels(&[
                ("README.md", r"C:\work\app\README.md"),
                ("notes", r"C:\work\notes"),
                ("readme.md", r"D:\docs\readme.md"),
                ("Readme.md", "src/Readme.md"),
            ]),
            [
                "README.md — app",
                "notes",
                "readme.md — docs",
                "Readme.md — src"
            ]
        );
    }

    #[test]
    fn duplicate_labels_handle_roots_and_missing_parents() {
        assert_eq!(
            disambiguate_labels(&[("a", r"C:\a"), ("a", "/a"), ("a", "a"), ("a", "")]),
            ["a — C:", "a", "a", "a"]
        );
    }

    #[test]
    fn typeahead_prefix_and_fallback() {
        let labels = ["My Apple", "Application", "项目文件", "文件夹", "重庆"];
        assert_eq!(find_typeahead_match(&labels, "APP", None), Some(1));
        assert_eq!(find_typeahead_match(&labels, "ple", None), Some(0));
        assert_eq!(find_typeahead_match(&labels, "Wj", None), Some(3));
        assert_eq!(find_typeahead_match(&labels, "cq", None), Some(4));
        assert_eq!(find_typeahead_match(&labels, "qing", None), Some(4));
        assert_eq!(find_typeahead_match(&labels, "xyz", None), None);
        assert_eq!(find_typeahead_match(&labels, "", None), None);
        assert_eq!(find_typeahead_match(&[], "a", Some(0)), None);
    }

    #[test]
    fn typeahead_cycles() {
        let labels = ["Apple", "Beta", "Apricot"];
        assert_eq!(find_typeahead_match(&labels, "a", Some(0)), Some(2));
        assert_eq!(find_typeahead_match(&labels, "A", Some(2)), Some(0));
        assert_eq!(find_typeahead_match(&labels, "ap", Some(0)), Some(0));
        assert_eq!(find_typeahead_match(&labels, "a", Some(9)), Some(0));
        assert_eq!(
            find_typeahead_match(&["文件", "文档"], "文", Some(0)),
            Some(1)
        );
    }

    #[test]
    fn grouping() {
        let rules = [".pdf".into(), "Report".into()];
        assert!(matches_rules("会议", "a.PDF", &rules));
        assert!(matches_rules("new REPORT", "a.doc", &rules));
        assert!(!matches_rules("会议", "a.pdf.bak", &rules));
    }
    #[test]
    fn sorting() {
        let mut items = [
            Item {
                name: "Zulu",
                is_folder: true,
                ..Default::default()
            },
            Item {
                name: "alpha",
                path: "a.txt",
                count: 2,
                ..Default::default()
            },
            Item {
                name: "Beta",
                path: "b.pdf",
                count: 2,
                last_used: 1,
                ..Default::default()
            },
        ];
        for (mode, names) in [
            (SortMode::Name, ["alpha", "Beta", "Zulu"]),
            (SortMode::Usage, ["Beta", "alpha", "Zulu"]),
            (SortMode::FolderFirst, ["Zulu", "alpha", "Beta"]),
            (SortMode::Extension, ["Zulu", "Beta", "alpha"]),
        ] {
            sort_items(&mut items, mode);
            assert_eq!(items.map(|i| i.name), names);
        }
    }
    #[test]
    fn empty_query_orders_by_frequency_recency_then_name() {
        let keys = ["Zulu", "Beta", "Alpha", "Delta", "Echo"].map(|n| SearchKey::new(n, ""));
        let usage = [(5, 1), (3, 8), (3, 8), (3, 7), (0, 0)];
        let lookup = |q: &str, limit| ranked_search(q, keys.iter().zip(usage), limit);
        assert_eq!(lookup("", 8), [0, 2, 1, 3, 4]);
        assert_eq!(lookup("  \t", 3), [0, 2, 1]);
        assert!(lookup("", 0).is_empty());
    }
    #[test]
    fn group_matches_follow_direct_hits_and_usage() {
        let group = Rc::new(SearchKey::new("开发", ""));
        let keys = [
            SearchKey::new("Editor", "").with_group(group.clone()),
            SearchKey::new("Terminal", "").with_group(group.clone()),
            SearchKey::new("Git", "").with_group(group),
            SearchKey::new("我的开发工具", ""),
            SearchKey::new("Other", ""),
        ];
        let usage = [(3, 1), (2, 10), (3, 5), (0, 0), (9, 99)];
        for query in ["开发", "kf", "kaifa"] {
            assert_eq!(quick_matches(query, keys.iter().zip(usage)), [3, 2, 0, 1]);
        }
    }

    #[test]
    fn ranked_search_matches() {
        let keys = [
            "My App",
            "Apple",
            "App",
            "App One",
            "App Two",
            "App Three",
            "App Four",
            "App Five",
            "App Six",
            "App Seven",
        ]
        .map(|name| SearchKey::new(name, "a.exe"));
        let lookup = |q: &str| {
            quick_matches(
                q,
                keys.iter()
                    .enumerate()
                    .map(|(i, k)| (k, (if i == 0 { 9 } else { 1 }, i as u64))),
            )
        };
        assert_eq!(lookup(" APP "), [2, 9, 8, 7, 6, 5, 4, 3]);
        assert_eq!(lookup(".EXE"), [0, 9, 8, 7, 6, 5, 4, 3]);
        assert_eq!(lookup(""), lookup(".exe"));
        assert!(lookup(".pdf").is_empty());
    }
    #[test]
    fn search() {
        let key = SearchKey::new("重庆文件", r"C:\工作\重庆文件.PDF");
        for q in ["庆文", "chongqing", "zhongqing", "cqwj", "WJ", ".pdf"] {
            assert!(key.matches(q), "{q}")
        }
        assert!(!key.matches(".doc"));
        let key = SearchKey::new("Visual Studio Code", "Code.exe");
        assert!(key.matches("vsc") && key.matches("STUDIO") && !key.matches(".ex"));
    }
}
