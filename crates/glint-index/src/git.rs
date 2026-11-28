//! Churn from `git log`. Optional: without git, every file has none and the report says so.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::{DateTime, TimeZone, Utc};

/// How far back churn looks.
pub const CHURN_DAYS: i64 = 90;
/// Half-life of a commit's weight, in days.
const CHURN_HALF_LIFE_D: f64 = 30.0;
const MAX_COMMITS: &str = "3000";

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Churn {
    /// Commits touching the file in [`CHURN_DAYS`].
    pub commits: u32,
    /// Those commits weighted by age (`0.5^(age_d / 30)`).
    pub weight: f64,
    pub last: Option<DateTime<Utc>>,
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let o = Command::new("git").arg("-C").arg(root).args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// The checkout's top folder, from git; `None` without git or outside a checkout.
pub fn toplevel(dir: &Path) -> Option<PathBuf> {
    git(dir, &["rev-parse", "--show-toplevel"]).map(|s| PathBuf::from(s.trim()))
}

/// `HEAD`'s commit, the cache key of an index.
pub fn head(root: &Path) -> Option<String> {
    git(root, &["rev-parse", "HEAD"]).map(|s| s.trim().to_owned())
}

/// Churn per path relative to the checkout. `None` when git cannot be run there.
pub fn churn(root: &Path, now: DateTime<Utc>) -> Option<HashMap<String, Churn>> {
    let since = format!("--since={CHURN_DAYS}.days");
    let log = git(root, &["-c", "core.quotePath=false", "log", "--no-merges", "--name-only", "--format=@@%ct", "-n", MAX_COMMITS, &since])?;
    Some(parse_log(&log, now))
}

fn parse_log(log: &str, now: DateTime<Utc>) -> HashMap<String, Churn> {
    let mut out: HashMap<String, Churn> = HashMap::new();
    let mut at: Option<DateTime<Utc>> = None;
    for line in log.lines() {
        if let Some(ts) = line.strip_prefix("@@") {
            at = ts.trim().parse::<i64>().ok().and_then(|s| Utc.timestamp_opt(s, 0).single());
            continue;
        }
        let path = line.trim();
        let Some(t) = at.filter(|_| !path.is_empty()) else { continue };
        let age_d = (now - t).num_seconds().max(0) as f64 / 86_400.0;
        let c = out.entry(path.to_owned()).or_default();
        c.commits += 1;
        c.weight += 0.5f64.powf(age_d / CHURN_HALF_LIFE_D);
        c.last = c.last.max(Some(t));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_name_only_log_with_ages() {
        let now = Utc.timestamp_opt(1_000_000_000 + 60 * 86_400, 0).unwrap();
        let log = format!("@@{}\n\nsrc/a.rs\nsrc/b.rs\n@@{}\n\nsrc/a.rs\n", 1_000_000_000 + 60 * 86_400, 1_000_000_000 + 30 * 86_400);
        let c = parse_log(&log, now);
        assert_eq!(c["src/a.rs"].commits, 2);
        assert!((c["src/a.rs"].weight - 1.5).abs() < 1e-9, "today counts 1, a month ago 0.5");
        assert_eq!(c["src/b.rs"].commits, 1);
        assert_eq!(c["src/a.rs"].last, Some(now));
    }
}
