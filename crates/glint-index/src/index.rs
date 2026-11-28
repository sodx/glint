//! One checkout's map (static scan plus churn), how event paths find their file in it, and the
//! in-memory cache that keeps indexing off every request.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

use crate::git::{self, Churn};
use crate::scan::{self, FileInfo};

/// An index younger than this is used without asking git whether `HEAD` moved.
const TRUST: Duration = Duration::from_secs(60);
/// Older than this, it is rebuilt even when `HEAD` did not move (edits, new files).
const MAX_AGE: Duration = Duration::from_secs(600);
const MAX_CHECKOUTS: usize = 32;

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
    pub files: Vec<FileInfo>,
    pub churn: HashMap<String, Churn>,
    /// `git log` could be read.
    pub git: bool,
    pub truncated: bool,
    pub built: DateTime<Utc>,
    pub took_ms: u64,
    by_path: HashMap<String, usize>,
    by_name: HashMap<String, Vec<usize>>,
}

impl Index {
    /// Scans the checkout at `root`. Blocking.
    pub fn build(root: &Path, project: String) -> Index {
        let t = Instant::now();
        let now = Utc::now();
        let s = scan::scan(root);
        let churn = git::churn(root, now);
        let mut ix = Index {
            root: root.to_path_buf(),
            project,
            head: git::head(root),
            git: churn.is_some(),
            churn: churn.unwrap_or_default(),
            truncated: s.truncated,
            files: s.files,
            built: now,
            took_ms: 0,
            by_path: HashMap::new(),
            by_name: HashMap::new(),
        };
        ix.reindex();
        ix.took_ms = u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX);
        ix
    }

    /// An index from files already scanned (tests, and callers that scan elsewhere).
    pub fn from_files(root: &Path, project: &str, files: Vec<FileInfo>, churn: HashMap<String, Churn>) -> Index {
        let mut ix = Index {
            root: root.to_path_buf(),
            project: project.to_owned(),
            head: None,
            git: !churn.is_empty(),
            churn,
            truncated: false,
            files,
            built: Utc::now(),
            took_ms: 0,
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
    p.ancestors().find(|d| d.join(".git").exists()).map(Path::to_path_buf)
}

struct Slot {
    index: Option<Arc<Index>>,
    building: bool,
    checked: Instant,
}

static CACHE: LazyLock<Mutex<HashMap<PathBuf, Slot>>> = LazyLock::new(Mutex::default);

fn cache() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Slot>> {
    CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What [`index_for`] could give.
pub enum Cached {
    Ready(Arc<Index>),
    /// Nothing cached yet; a build was started.
    Building,
}

/// The index of the checkout at `root`, from the cache when fresh. A stale one is served while a
/// rebuild runs in the background. With nothing cached, `wait` builds it now (on a blocking
/// thread); otherwise a build starts and the answer is [`Cached::Building`].
pub async fn index_for(root: PathBuf, project: String, wait: bool) -> Cached {
    let (cur, building, checked) = {
        let c = cache();
        match c.get(&root) {
            Some(s) => (s.index.clone(), s.building, s.checked),
            None => (None, false, Instant::now()),
        }
    };
    if let Some(ix) = &cur {
        let age = Utc::now().signed_duration_since(ix.built).to_std().unwrap_or_default();
        let fresh = checked.elapsed() < TRUST
            || (age < MAX_AGE && {
                let r = root.clone();
                let head = tokio::task::spawn_blocking(move || git::head(&r)).await.ok().flatten();
                head == ix.head
            });
        if fresh {
            if let Some(s) = cache().get_mut(&root) {
                s.checked = Instant::now();
            }
            return Cached::Ready(ix.clone());
        }
        if !building {
            spawn_build(root, project);
        }
        return Cached::Ready(ix.clone());
    }
    if wait {
        let r = root.clone();
        let p = project.clone();
        let Ok(ix) = tokio::task::spawn_blocking(move || Index::build(&r, p)).await else { return Cached::Building };
        let ix = Arc::new(ix);
        store(root, ix.clone());
        return Cached::Ready(ix);
    }
    if !building {
        spawn_build(root, project);
    }
    Cached::Building
}

fn store(root: PathBuf, ix: Arc<Index>) {
    let mut c = cache();
    if c.len() >= MAX_CHECKOUTS && !c.contains_key(&root) {
        c.clear();
    }
    tracing::debug!(root = %root.display(), files = ix.files.len(), ms = ix.took_ms, "indexed checkout");
    c.insert(root, Slot { index: Some(ix), building: false, checked: Instant::now() });
}

fn spawn_build(root: PathBuf, project: String) {
    {
        let mut c = cache();
        let s = c.entry(root.clone()).or_insert(Slot { index: None, building: false, checked: Instant::now() });
        if s.building {
            return;
        }
        s.building = true;
    }
    let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
    rt.spawn(async move {
        let r = root.clone();
        match tokio::task::spawn_blocking(move || Index::build(&r, project)).await {
            Ok(ix) => store(root, Arc::new(ix)),
            Err(_) => {
                if let Some(s) = cache().get_mut(&root) {
                    s.building = false;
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

    fn ix(paths: &[&str]) -> Index {
        let files = paths.iter().map(|p| FileInfo { path: (*p).into(), ..FileInfo::default() }).collect();
        Index::from_files(Path::new("/repo"), "shop", files, HashMap::new())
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
