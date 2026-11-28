//! The code map: every source file of the checkout as a tree, with the fragile ones highlighted.
//! Same evidence and score as the ranking (`rank`); this is another way to look at it.

use std::collections::BTreeMap;

use glint_core::Hub;
use serde::Serialize;

use crate::{Request, Spot, evidence, headline, rank};

/// Files listed at most (the index has its own, larger cap).
const MAX_MAP_FILES: usize = 20_000;
/// Lines of text an agent gets at most.
const TEXT_LINES: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Low,
    Medium,
    High,
}

impl Level {
    /// High: something broke in it. Medium: it was on a failing stack or ran slow queries, or its
    /// static score alone is very high. Low: a high static score (churn, use, no test). Runtime
    /// evidence decides first, so a young repository where every file churns is not all marked.
    pub fn of(s: &Spot) -> Option<Level> {
        if s.broke_here > 0 {
            Some(Level::High)
        } else if s.failures > 0 || s.slow_queries > 0 || s.score >= 7.0 {
            Some(Level::Medium)
        } else if s.score >= 5.0 {
            Some(Level::Low)
        } else {
            None
        }
    }

    fn word(self) -> &'static str {
        match self {
            Level::High => "HIGH",
            Level::Medium => "medium",
            Level::Low => "low",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct MapFile {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub test: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub lines: u32,
    /// Score, reasons and failing functions, for highlighted files only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spot: Option<Spot>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Counts {
    pub high: usize,
    pub medium: usize,
    pub low: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct CodeMap {
    pub project: String,
    pub root: Option<String>,
    pub root_from: String,
    pub git: bool,
    pub pending: bool,
    pub stale: bool,
    pub indexed_at: Option<String>,
    pub headline: String,
    pub counts: Counts,
    /// Files in the checkout (or under `path`), sorted by path; tests marked.
    pub files: Vec<MapFile>,
    pub truncated: bool,
}

/// The code map of `req.project` (`req.path` narrows it to a folder).
pub async fn code_map(hub: &Hub, req: &Request) -> Result<CodeMap, String> {
    let project = req.project.trim();
    if project.is_empty() || project == "*" {
        return Err("the code map is per project: name one".into());
    }
    let ev = evidence(hub, project, req).await?;
    let spots = rank(ev.ix.as_deref(), &ev.rt, ev.now);
    let headline = headline(&spots, ev.in_window, ev.ix.is_some(), ev.pending, ev.root.is_some(), ev.now);
    let mut by_path: BTreeMap<String, Spot> = spots.into_iter().map(|s| (s.path.clone(), s)).collect();
    let mut files: Vec<MapFile> = match &ev.ix {
        Some(ix) => ix
            .files
            .iter()
            .map(|f| {
                let spot = by_path.remove(&f.path);
                MapFile { path: f.path.clone(), level: spot.as_ref().and_then(Level::of), test: f.is_test, lines: f.lines, spot }
            })
            .collect(),
        None => Vec::new(),
    };
    // failures in files the index does not have (no checkout, or outside it)
    files.extend(by_path.into_values().map(|s| MapFile { path: s.path.clone(), level: Level::of(&s), test: false, lines: s.lines, spot: Some(s) }));
    for f in &mut files {
        if f.level.is_none() {
            f.spot = None;
        }
    }
    if let Some(p) = req.path.as_deref().map(|p| p.trim().trim_start_matches("./").trim_end_matches('/')).filter(|p| !p.is_empty()) {
        files.retain(|f| f.path == p || f.path.strip_prefix(p).is_some_and(|r| r.starts_with('/')));
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let truncated = files.len() > MAX_MAP_FILES;
    files.truncate(MAX_MAP_FILES);
    let mut counts = Counts::default();
    for f in &files {
        match f.level {
            Some(Level::High) => counts.high += 1,
            Some(Level::Medium) => counts.medium += 1,
            Some(Level::Low) => counts.low += 1,
            None => {}
        }
    }
    Ok(CodeMap {
        project: project.to_owned(),
        root: ev.root.as_ref().map(|r| r.display().to_string()),
        root_from: ev.root_from,
        git: ev.ix.as_ref().is_some_and(|ix| ix.git),
        pending: ev.pending,
        stale: ev.stale,
        indexed_at: ev.ix.as_ref().map(|ix| ix.built.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
        headline,
        counts,
        files,
        truncated,
    })
}

fn folder(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

fn file_line(f: &MapFile, indent: &str) -> String {
    let name = f.path.rsplit('/').next().unwrap_or(&f.path);
    match (&f.level, &f.spot) {
        (Some(l), Some(s)) => format!("{indent}{} {name} {:.1} — {}", l.word(), s.score, s.reasons.iter().take(3).cloned().collect::<Vec<_>>().join(" · ")),
        _ => format!("{indent}{name}{}", if f.test { " (test)" } else { "" }),
    }
}

/// The map as text: folders with their file counts and highlighted files under them. Without a
/// `path`, folders with nothing fragile are summed up in one line; with one, every file is listed.
pub fn render(m: &CodeMap, path: Option<&str>) -> String {
    let mut t = match &m.root {
        Some(root) => format!("Code map of {root} ({} files{}{})\n", m.files.len(), if m.git { ", git churn 90 d" } else { "" }, if m.pending { ", still indexing" } else { "" }),
        None => format!("Code map of {} (no checkout on this machine: {}; files that failed only)\n", m.project, m.root_from),
    };
    t.push_str(&m.headline);
    t.push('\n');
    t.push_str(&format!("Fragile: {} high, {} medium, {} low.\n", m.counts.high, m.counts.medium, m.counts.low));
    let all = path.is_some_and(|p| !p.trim().is_empty());
    let mut folders: BTreeMap<&str, Vec<&MapFile>> = BTreeMap::new();
    for f in &m.files {
        folders.entry(folder(&f.path)).or_default().push(f);
    }
    let (mut quiet_folders, mut quiet_files, mut lines) = (0usize, 0usize, 0usize);
    for (dir, fs) in &folders {
        let hot: Vec<&&MapFile> = fs.iter().filter(|f| f.level.is_some()).collect();
        if !all && hot.is_empty() {
            quiet_folders += 1;
            quiet_files += fs.len();
            continue;
        }
        if lines >= TEXT_LINES {
            t.push_str("… (cut; pass path=<folder> to see one folder in full)\n");
            break;
        }
        t.push_str(&format!("{}/ ({} files)\n", if dir.is_empty() { "." } else { dir }, fs.len()));
        lines += 1;
        let shown: Vec<&MapFile> = if all { fs.clone() } else { hot.into_iter().copied().collect() };
        for f in shown {
            t.push_str(&file_line(f, "  "));
            t.push('\n');
            lines += 1;
        }
    }
    if quiet_folders > 0 {
        t.push_str(&format!("{quiet_folders} other folders ({quiet_files} files) have nothing fragile.\n"));
    }
    t.push_str("glint_fragile path=<file> explains one file; glint_fragile tree=true path=<folder> lists a folder in full.\n");
    t
}
