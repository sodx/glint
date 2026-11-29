//! One checkout's map (records per file, the call and import graph, churn), how event paths find
//! their file in it, and the caches that keep indexing off every request: in memory per checkout,
//! and on disk (`set_cache_dir`) so a restarted glintd answers at once from the last index.
//!
//! Auto-update: every request after a short pause starts a background refresh that lists the
//! files again, re-parses only those whose size or mtime changed, rebuilds the graph and saves.
//! Requests never wait for it: they get the last index, marked `stale` while a refresh runs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::git::{self, Churn};
use crate::graph::{self, Graph};
use crate::scan::{self, FileInfo, FileRecord};

/// A request this soon after the last check is answered without looking at the files again.
const RECHECK: Duration = Duration::from_secs(2);
/// Churn is read again when HEAD moves, or after this long.
const CHURN_MAX_AGE: Duration = Duration::from_secs(600);
const MAX_CHECKOUTS: usize = 32;
/// Files over all indexes kept in memory; the least recently used checkouts go first.
const MAX_FILES_IN_MEMORY: usize = 250_000;
/// Saved indexes: one not used for this long, or whose checkout is gone, is deleted at start;
/// past `MAX_SAVED_BYTES` in all, the least recently used go.
const SAVED_MAX_AGE: Duration = Duration::from_secs(30 * 86_400);
const MAX_SAVED_BYTES: u64 = 500 * 1024 * 1024;
/// Bumped when the saved format changes; an old file is ignored.
const SAVED_VERSION: u32 = 4;

/// Path components that mark someone else's code in a stack frame.
const FOREIGN: &[&str] = &[
    "node_modules", "vendor", "site-packages", "dist-packages", ".cargo", ".rustup", "rustc", "bower_components", "third_party",
    "Pods", ".venv", "venv", "__pycache__", "<frozen importlib._bootstrap>",
];

#[derive(Debug)]
pub struct Index {
    pub root: PathBuf,
    pub project: String,
    pub head: Option<String>,
    pub records: Vec<FileRecord>,
    pub graph: Graph,
    pub files: Vec<FileInfo>,
    pub churn: HashMap<String, Churn>,
    churn_head: Option<String>,
    churn_at: DateTime<Utc>,
    /// `git log` could be read.
    pub git: bool,
    pub truncated: bool,
    pub built: DateTime<Utc>,
    pub took_ms: u64,
    /// Files parsed by the last refresh (the rest were reused).
    pub parsed: usize,
    by_path: HashMap<String, usize>,
    by_name: HashMap<String, Vec<usize>>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    v: u32,
    root: PathBuf,
    project: String,
    head: Option<String>,
    git: bool,
    truncated: bool,
    built: DateTime<Utc>,
    churn: HashMap<String, Churn>,
    churn_head: Option<String>,
    churn_at: DateTime<Utc>,
    records: Vec<FileRecord>,
}

impl Index {
    /// Scans the checkout at `root` from nothing. Blocking.
    pub fn build(root: &Path, project: String) -> Index {
        Index::refresh(root, project, None)
    }

    /// Scans the checkout at `root`, reusing `prev`'s records of unchanged files and its churn
    /// while HEAD has not moved. Blocking.
    pub fn refresh(root: &Path, project: String, prev: Option<&Index>) -> Index {
        let t = Instant::now();
        let now = Utc::now();
        let old: HashMap<String, FileRecord> = prev.map(|p| p.records.iter().map(|r| (r.path.clone(), r.clone())).collect()).unwrap_or_default();
        let s = scan::scan(root, &old);
        let head = git::head(root);
        let reuse = prev.filter(|p| p.git && p.churn_head == head && (now - p.churn_at).to_std().unwrap_or_default() < CHURN_MAX_AGE);
        let (churn, git, churn_at) = match reuse {
            Some(p) => (p.churn.clone(), true, p.churn_at),
            None => match git::churn(root, now) {
                Some(c) => (c, true, now),
                None => (HashMap::new(), false, now),
            },
        };
        let mut ix = Index::assemble(root, project, head.clone(), s.records, churn, git, s.truncated, now);
        ix.churn_head = head;
        ix.churn_at = churn_at;
        ix.parsed = s.parsed;
        ix.took_ms = u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX);
        ix
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(root: &Path, project: String, head: Option<String>, records: Vec<FileRecord>, churn: HashMap<String, Churn>, git: bool, truncated: bool, built: DateTime<Utc>) -> Index {
        let graph = graph::build(&records);
        let files = scan::link(&records, &graph);
        let mut ix = Index {
            root: root.to_path_buf(),
            project,
            churn_head: head.clone(),
            head,
            records,
            graph,
            files,
            churn,
            churn_at: built,
            git,
            truncated,
            built,
            took_ms: 0,
            parsed: 0,
            by_path: HashMap::new(),
            by_name: HashMap::new(),
        };
        ix.reindex();
        ix
    }

    /// An index from files already linked (tests, and one-file views). No graph.
    pub fn from_files(root: &Path, project: &str, files: Vec<FileInfo>, churn: HashMap<String, Churn>) -> Index {
        let mut ix = Index {
            root: root.to_path_buf(),
            project: project.to_owned(),
            head: None,
            records: Vec::new(),
            graph: Graph::default(),
            git: !churn.is_empty(),
            churn,
            churn_head: None,
            churn_at: Utc::now(),
            truncated: false,
            files,
            built: Utc::now(),
            took_ms: 0,
            parsed: 0,
            by_path: HashMap::new(),
            by_name: HashMap::new(),
        };
        ix.reindex();
        ix
    }

    fn reindex(&mut self) {
        self.by_path = self.files.iter().enumerate().map(|(i, f)| (f.path.clone(), i)).collect();
        self.by_name.clear();
        for (i, f) in self.files.iter().enumerate() {
            let name = f.path.rsplit('/').next().unwrap_or(&f.path).to_owned();
            self.by_name.entry(name).or_default().push(i);
        }
    }

    /// Index of `rel` in `files` (and `records`, which share the order).
    pub fn position(&self, rel: &str) -> Option<usize> {
        self.by_path.get(rel).copied()
    }

    fn save(&self) {
        let Some(path) = saved_path(&self.root) else { return };
        let saved = Saved {
            v: SAVED_VERSION,
            root: self.root.clone(),
            project: self.project.clone(),
            head: self.head.clone(),
            git: self.git,
            truncated: self.truncated,
            built: self.built,
            churn: self.churn.clone(),
            churn_head: self.churn_head.clone(),
            churn_at: self.churn_at,
            records: self.records.clone(),
        };
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, serde_json::to_vec(&saved).map_err(std::io::Error::other)?)?;
            std::fs::rename(tmp, &path)
        };
        if let Err(e) = write() {
            tracing::debug!(error = %e, path = %path.display(), "could not save the code index");
        }
    }

    /// The last saved index of `root`, when there is one of this format and project.
    fn load(root: &Path, project: &str) -> Option<Index> {
        let path = saved_path(root)?;
        let bytes = std::fs::read(&path).ok()?;
        // used now: what `prune_saved` keeps longest
        let _ = std::fs::File::options().append(true).open(&path).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        let s: Saved = serde_json::from_slice(&bytes).ok()?;
        if s.v != SAVED_VERSION || s.root != root || s.project != project {
            return None;
        }
        let mut ix = Index::assemble(root, s.project, s.head, s.records, s.churn, s.git, s.truncated, s.built);
        ix.churn_head = s.churn_head;
        ix.churn_at = s.churn_at;
        Some(ix)
    }

    pub fn get(&self, rel: &str) -> Option<&FileInfo> {
        self.by_path.get(rel).map(|&i| &self.files[i])
    }

    /// The indexed file an event's path names. Paths point at whatever checkout ran the code (a
    /// linked worktree, a container's `/srv/app`), so the longest suffix of two or more components
    /// that is an indexed path wins; a bare file name only when it is unique. Paths through
    /// vendored or installed code never match.
    pub fn lookup(&self, path: &str) -> Option<usize> {
        let norm = path.replace('\\', "/");
        let parts: Vec<&str> = norm.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
        if parts.is_empty() || parts.iter().any(|p| FOREIGN.contains(p)) {
            return None;
        }
        for k in 0..parts.len().saturating_sub(1) {
            if let Some(&i) = self.by_path.get(&parts[k..].join("/")) {
                return Some(i);
            }
        }
        match self.by_name.get(*parts.last()?).map(Vec::as_slice) {
            Some([only]) => Some(*only),
            _ => None,
        }
    }
}

/// The checkout folder holding `path` (nearest ancestor with `.git`), when it is on this machine.
pub fn checkout_of(path: &str) -> Option<PathBuf> {
    let p = Path::new(path);
    if !p.is_absolute() {
        return None;
    }
    p.ancestors().find(|d| d.join(".git").exists()).filter(|d| !foreign(d)).map(Path::to_path_buf)
}

/// A checkout that is not a project of the user's: package managers' and tools' own clones
/// (Homebrew's taps, a gem or package installed from git) and a dotfiles repository at the home
/// folder, which would make all of home one project. Indexing those costs minutes and tens of MB
/// for nothing, and would let `/v1/source` serve their files.
fn foreign(root: &Path) -> bool {
    const PREFIXES: &[&str] = &["/opt/homebrew", "/usr/local/Homebrew", "/home/linuxbrew", "/usr/lib/", "/usr/share/", "/System/", "/Library/", "/Applications/"];
    const PARTS: &[&str] = &["node_modules", "site-packages", "dist-packages", ".cargo", ".rustup", ".npm", ".pnpm-store", "Library", ".gem", ".composer", ".local"];
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if root.parent().is_none() || home.as_deref() == Some(root) {
        return true;
    }
    let s = root.to_string_lossy();
    if PREFIXES.iter().any(|p| s.starts_with(p) || s == p.trim_end_matches('/')) {
        return true;
    }
    let rel = home.as_deref().and_then(|h| root.strip_prefix(h).ok()).unwrap_or(root);
    // iCloud Drive lives in ~/Library and holds real projects.
    if rel.starts_with("Library/Mobile Documents") {
        return false;
    }
    rel.components().any(|c| PARTS.iter().any(|p| c.as_os_str() == *p))
}

static CACHE_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Where indexes are saved between runs (glintd: `index/` next to its database). `None`: memory
/// only. Old saved indexes there are pruned on a background thread (`prune_saved`).
pub fn set_cache_dir(dir: Option<PathBuf>) {
    if let Some(d) = dir.clone() {
        let _ = std::thread::Builder::new().name("glint-index-prune".into()).spawn(move || prune_saved(&d, SAVED_MAX_AGE, MAX_SAVED_BYTES));
    }
    *CACHE_DIR.write().unwrap_or_else(std::sync::PoisonError::into_inner) = dir;
}

/// Deletes saved indexes whose checkout is gone (a removed worktree or branch folder), ones not
/// used for `max_age`, leftovers of an interrupted save, then the least recently used until the
/// rest fits in `max_bytes`.
pub(crate) fn prune_saved(dir: &Path, max_age: Duration, max_bytes: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let now = std::time::SystemTime::now();
    let mut kept: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        let Ok(meta) = e.metadata() else { continue };
        let used = meta.modified().unwrap_or(now);
        let old = now.duration_since(used).unwrap_or_default() > max_age;
        let gone = path.extension().is_some_and(|x| x == "json") && saved_root(&path).is_some_and(|r| !r.is_dir());
        if path.extension().is_some_and(|x| x == "tmp") || (path.extension().is_some_and(|x| x == "json") && (old || gone)) {
            let _ = std::fs::remove_file(&path);
        } else if path.extension().is_some_and(|x| x == "json") {
            kept.push((used, meta.len(), path));
        }
    }
    kept.sort_by_key(|(used, ..)| std::cmp::Reverse(*used));
    let mut total = 0;
    for (_, len, path) in kept {
        total += len;
        if total > max_bytes {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The checkout a saved index belongs to, read from the start of the file (`root` comes second).
fn saved_root(path: &Path) -> Option<PathBuf> {
    use std::io::Read as _;
    let mut head = vec![0u8; 8192];
    let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut head)).ok()?;
    let text = String::from_utf8_lossy(&head[..n]);
    let at = text.find("\"root\":")? + 7;
    let mut de = serde_json::Deserializer::from_str(&text[at..]);
    PathBuf::deserialize(&mut de).ok()
}

/// `<cache dir>/<folder name>-<hash of the path>.json`.
fn saved_path(root: &Path) -> Option<PathBuf> {
    let dir = CACHE_DIR.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()?;
    // FNV-1a: stable across runs and Rust versions, unlike DefaultHasher
    let h = root.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    let name: String = root.file_name().map(|n| n.to_string_lossy().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect()).unwrap_or_default();
    Some(dir.join(format!("{name}-{h:016x}.json")))
}

struct Slot {
    index: Option<Arc<Index>>,
    /// Last asked for: the least recently used checkout leaves memory first.
    used: Instant,
    building: bool,
    checked: Instant,
    /// A refresh has confirmed the index matches the files (false for one loaded from disk).
    verified: bool,
}

static CACHE: LazyLock<Mutex<HashMap<PathBuf, Slot>>> = LazyLock::new(Mutex::default);

fn cache() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Slot>> {
    CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What [`index_for`] could give.
pub enum Cached {
    /// The newest index; `stale` until a refresh has confirmed it (an index loaded from disk, not
    /// yet checked against the files).
    Ready { index: Arc<Index>, stale: bool },
    /// Nothing indexed yet; a build was started.
    Building,
}

/// The index of the checkout at `root`. Never waits for a refresh: an index in memory is
/// returned at once, and (unless checked in the last two seconds) a background refresh starts.
/// With nothing in memory, the saved index is loaded; with none saved, `wait` builds it now (on
/// a blocking thread), else a build starts and the answer is [`Cached::Building`].
pub async fn index_for(root: PathBuf, project: String, wait: bool) -> Cached {
    let (cur, building, checked, verified) = {
        let mut c = cache();
        match c.get_mut(&root) {
            Some(s) => {
                s.used = Instant::now();
                (s.index.clone(), s.building, s.checked, s.verified)
            }
            None => (None, false, Instant::now(), false),
        }
    };
    if let Some(ix) = cur {
        if !building && checked.elapsed() >= RECHECK {
            spawn_refresh(root, project, Some(ix.clone()));
        }
        return Cached::Ready { index: ix, stale: !verified };
    }
    if !building {
        let (r, p) = (root.clone(), project.clone());
        if let Ok(Some(ix)) = tokio::task::spawn_blocking(move || Index::load(&r, &p)).await {
            let ix = Arc::new(ix);
            store(root.clone(), ix.clone(), false);
            spawn_refresh(root, project, Some(ix.clone()));
            return Cached::Ready { index: ix, stale: true };
        }
    }
    if wait && !building {
        let r = root.clone();
        let Ok(ix) = tokio::task::spawn_blocking(move || {
            let ix = Index::build(&r, project);
            ix.save();
            ix
        })
        .await
        else {
            return Cached::Building;
        };
        let ix = Arc::new(ix);
        store(root, ix.clone(), true);
        return Cached::Ready { index: ix, stale: false };
    }
    if !building {
        spawn_refresh(root, project, None);
    }
    Cached::Building
}

/// Rebuilds the index of `root` now and stores it (tests, and callers that just wrote files).
pub async fn refresh_now(root: PathBuf, project: String) -> Option<Arc<Index>> {
    let prev = cache().get(&root).and_then(|s| s.index.clone());
    let r = root.clone();
    let ix = tokio::task::spawn_blocking(move || {
        let ix = Index::refresh(&r, project, prev.as_deref());
        ix.save();
        ix
    })
    .await
    .ok()?;
    let ix = Arc::new(ix);
    store(root, ix.clone(), true);
    Some(ix)
}

/// Forgets the in-memory index of `root` (tests: the next request loads the saved one).
#[cfg(test)]
pub(crate) fn forget(root: &Path) {
    cache().remove(root);
}

fn store(root: PathBuf, ix: Arc<Index>, checked: bool) {
    let mut c = cache();
    tracing::debug!(root = %root.display(), files = ix.files.len(), parsed = ix.parsed, ms = ix.took_ms, "indexed checkout");
    // a loaded-from-disk index counts as never checked, so the next request refreshes it
    let at = if checked { Instant::now() } else { Instant::now().checked_sub(RECHECK).unwrap_or_else(Instant::now) };
    c.insert(root.clone(), Slot { index: Some(ix), used: Instant::now(), building: false, checked: at, verified: checked });
    evict(&mut c, &root);
}

/// Drops the least recently used indexes (never `keep`, never one being rebuilt) until at most
/// `MAX_CHECKOUTS` are held and their files fit in `MAX_FILES_IN_MEMORY`. A dropped index is
/// loaded from disk again when it is next asked for.
fn evict(c: &mut HashMap<PathBuf, Slot>, keep: &Path) {
    loop {
        let held = c.values().filter(|s| s.index.is_some()).count();
        let files: usize = c.values().filter_map(|s| s.index.as_ref()).map(|ix| ix.files.len()).sum();
        if held <= MAX_CHECKOUTS && files <= MAX_FILES_IN_MEMORY {
            return;
        }
        let Some(oldest) = c.iter().filter(|(r, s)| s.index.is_some() && !s.building && r.as_path() != keep).min_by_key(|(_, s)| s.used).map(|(r, _)| r.clone()) else { return };
        c.remove(&oldest);
    }
}

fn spawn_refresh(root: PathBuf, project: String, prev: Option<Arc<Index>>) {
    {
        let mut c = cache();
        let s = c.entry(root.clone()).or_insert(Slot { index: None, used: Instant::now(), building: false, checked: Instant::now(), verified: false });
        if s.building {
            return;
        }
        s.building = true;
        s.checked = Instant::now();
    }
    let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
    rt.spawn(async move {
        let r = root.clone();
        let res = tokio::task::spawn_blocking(move || {
            let ix = Index::refresh(&r, project, prev.as_deref());
            // nothing changed: keep the previous Arc (and skip writing the same file again)
            let same = prev.as_ref().is_some_and(|p| ix.parsed == 0 && p.records.len() == ix.records.len() && p.head == ix.head && p.churn_at == ix.churn_at);
            if same {
                return None;
            }
            ix.save();
            Some(ix)
        })
        .await;
        match res {
            Ok(Some(ix)) => store(root, Arc::new(ix), true),
            Ok(None) => {
                // checked: nothing changed
                if let Some(s) = cache().get_mut(&root) {
                    s.building = false;
                    s.checked = Instant::now();
                    s.verified = true;
                }
            }
            Err(_) => {
                if let Some(s) = cache().get_mut(&root) {
                    s.building = false;
                    s.checked = Instant::now();
                }
            }
        }
    });
}

/// The absolute path of `rel` in a cached checkout of `project`, when that checkout indexed it.
/// What `/v1/source` and `/v1/open` use for a fragile row that has no event.
pub fn resolve_file(project: &str, rel: &str) -> Option<PathBuf> {
    let c = cache();
    c.values().filter_map(|s| s.index.as_ref()).filter(|ix| ix.project == project).find_map(|ix| ix.get(rel).map(|_| ix.root.join(rel)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_indexes_of_gone_or_unused_checkouts_are_pruned() {
        let dir = std::env::temp_dir().join(format!("glint-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("live-repo");
        std::fs::create_dir_all(&live).unwrap();
        let saved = |name: &str, root: &Path, bytes: usize| {
            let p = dir.join(format!("{name}.json"));
            std::fs::write(&p, format!("{{\"v\":4,\"root\":{},\"pad\":\"{}\"}}", serde_json::to_string(root).unwrap(), "x".repeat(bytes))).unwrap();
            p
        };
        let kept = saved("live", &live, 10);
        let gone = saved("gone", &dir.join("deleted-worktree"), 10);
        let old = saved("old", &live, 10);
        std::fs::File::options().append(true).open(&old).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(40 * 86_400)).unwrap();
        let tmp = dir.join("half.tmp");
        std::fs::write(&tmp, "x").unwrap();
        let big = saved("big", &live, 5000);
        std::fs::File::options().append(true).open(&big).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(86_400)).unwrap();
        prune_saved(&dir, SAVED_MAX_AGE, 1000);
        assert!(kept.exists());
        assert!(!gone.exists() && !old.exists() && !tmp.exists());
        assert!(!big.exists(), "over the size cap, the least recently used goes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_least_recently_used_index_leaves_memory_first() {
        let mut c = HashMap::new();
        let t0 = Instant::now();
        for i in 0..=MAX_CHECKOUTS {
            let root = PathBuf::from(format!("/r{i}"));
            let mut x = ix(&["a.py"]);
            x.root = root.clone();
            c.insert(root, Slot { index: Some(Arc::new(x)), used: t0 + Duration::from_millis(i as u64), building: false, checked: t0, verified: true });
        }
        c.get_mut(Path::new("/r0")).unwrap().used = t0 + Duration::from_secs(60);
        evict(&mut c, Path::new(&format!("/r{MAX_CHECKOUTS}")));
        assert_eq!(c.len(), MAX_CHECKOUTS);
        assert!(c.contains_key(Path::new("/r0")), "used just now");
        assert!(!c.contains_key(Path::new("/r1")), "the oldest goes, only it");
    }

    fn ix(paths: &[&str]) -> Index {
        let files = paths.iter().map(|p| FileInfo { path: (*p).into(), ..FileInfo::default() }).collect();
        Index::from_files(Path::new("/repo"), "shop", files, HashMap::new())
    }

    #[test]
    fn tools_own_clones_are_not_projects() {
        assert!(foreign(Path::new("/opt/homebrew/Library/Taps/homebrew/homebrew-core")));
        assert!(foreign(Path::new("/usr/local/Homebrew")));
        assert!(foreign(Path::new("/")));
        assert!(foreign(Path::new("/srv/app/node_modules/left-pad")));
        assert!(foreign(Path::new("/srv/venv/lib/python3.12/site-packages/pkg")));
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            assert!(foreign(&home));
            assert!(foreign(&home.join("Library/Caches/x")));
            assert!(foreign(&home.join(".cargo/git/checkouts/serde")));
            assert!(!foreign(&home.join("Projects/shop")));
            assert!(!foreign(&home.join("Library/Mobile Documents/com~apple~CloudDocs/shop")));
        }
        assert!(!foreign(Path::new("/srv/app")));
    }

    #[test]
    fn event_paths_find_their_file_from_any_checkout() {
        let x = ix(&["crates/a/src/lib.rs", "crates/b/src/lib.rs", "app/pricing.py", "src/main.rs"]);
        let at = |p: &str| x.lookup(p).map(|i| x.files[i].path.as_str());
        assert_eq!(at("/Users/me/shop/.claude/worktrees/x/crates/a/src/lib.rs"), Some("crates/a/src/lib.rs"));
        assert_eq!(at("/srv/app/app/pricing.py"), Some("app/pricing.py"));
        assert_eq!(at("app/pricing.py"), Some("app/pricing.py"));
        assert_eq!(at("pricing.py"), Some("app/pricing.py"), "a unique name matches alone");
        assert_eq!(at("lib.rs"), None, "an ambiguous name does not");
        assert_eq!(at("/Users/me/.cargo/registry/src/x/src/main.rs"), None, "installed code never counts");
        assert_eq!(at("/srv/app/node_modules/app/pricing.py"), None);
    }
}
