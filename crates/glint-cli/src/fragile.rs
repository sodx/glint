//! `glint fragile`: the fragile code map of this directory's project, from glintd (the same
//! ranking as the window's Fragile view and the MCP tool `glint_fragile`).

use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Args {
    pub path: Option<String>,
    pub project: Option<String>,
    pub limit: usize,
    pub json: bool,
}

/// The checkout holding `dir`: the nearest ancestor with `.git`.
fn checkout(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().find(|d| d.join(".git").exists()).map(Path::to_path_buf)
}

/// `path` as the map names files: relative to the checkout, `/`-separated.
fn relative(cwd: &Path, root: Option<&Path>, path: &str) -> String {
    let full = cwd.join(path);
    let full = full.canonicalize().unwrap_or(full);
    let root = root.map(|r| r.canonicalize().unwrap_or_else(|_| r.to_path_buf()));
    match root.as_deref().and_then(|r| full.strip_prefix(r).ok()) {
        Some(rel) => rel.to_string_lossy().replace('\\', "/"),
        None => path.trim_start_matches("./").to_owned(),
    }
}

pub fn run(base: &str, a: &Args) -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let cwd_s = cwd.display().to_string();
    let project = a
        .project
        .clone()
        .or_else(|| glint_core::project::resolve(&cwd_s).map(|r| r.project).or_else(|| glint_core::project::folder_name(&cwd_s)))
        .ok_or("no project here; pass -p <project>")?;
    let root = checkout(&cwd);
    let mut url = format!("{}/v1/fragile?project={}&limit={}", base.trim_end_matches('/'), enc(&project), a.limit.clamp(1, 200));
    if a.project.is_none() || root.is_some() {
        url.push_str(&format!("&root={}", enc(&cwd_s)));
    }
    if let Some(p) = &a.path {
        url.push_str(&format!("&path={}", enc(&relative(&cwd, root.as_deref(), p))));
    }
    // A first map of a big repository takes a moment.
    let http = crate::client::builder().timeout_connect(Duration::from_secs(1)).timeout(Duration::from_secs(120)).build();
    let res = match http.get(&url).call() {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => {
            let body: serde_json::Value = r.into_json().unwrap_or_default();
            return Err(body["error"].as_str().unwrap_or("glintd refused the request").to_owned());
        }
        Err(e) => return Err(format!("could not reach glintd at {base}: {e}")),
    };
    let body: serde_json::Value = res.into_json().map_err(|e| e.to_string())?;
    if a.json {
        let mut body = body;
        if let Some(o) = body.as_object_mut() {
            o.remove("text");
        }
        println!("{}", serde_json::to_string_pretty(&body).unwrap_or_default());
    } else {
        print!("{}", body["text"].as_str().unwrap_or_default().replace("glint_fragile path=<file>", "glint fragile <file>").replace("glint_events id=<id>", "the window (f)"));
    }
    Ok(())
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_become_checkout_relative() {
        let root = std::env::temp_dir().join(format!("glint-fragile-cli-{}", std::process::id()));
        std::fs::create_dir_all(root.join("app/sub")).unwrap();
        std::fs::write(root.join("app/a.py"), "").unwrap();
        assert_eq!(relative(&root.join("app/sub"), Some(&root), "../a.py"), "app/a.py");
        assert_eq!(relative(&root, Some(&root), "./app/a.py"), "app/a.py");
        assert_eq!(relative(&root, None, "./x/y.rs"), "x/y.rs");
        let _ = std::fs::remove_dir_all(root);
    }
}
