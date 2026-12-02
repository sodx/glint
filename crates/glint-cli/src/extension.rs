//! Glint's Chrome extension (`extension/`, ADR 0009) for people who have Glint.app or `glint`
//! but not the repository. Its files are embedded here like the SDKs, and copied to
//! `~/.glint/extension`, a path that never changes, so Chrome's "Load unpacked" keeps pointing at
//! it and an update reaches Chrome the next time the extension is reloaded there.
//!
//! The copy is made by `glint install`, by `glint sync-sdk` (which Glint.app runs at every start)
//! and by `glint extension`, only when it is missing or its manifest names an older version, and
//! always through a new folder and a rename, so Chrome never reads half of an update.

use std::fs;
use std::path::{Path, PathBuf};

macro_rules! ext_files {
    ($($path:literal),* $(,)?) => { &[$(($path, include_bytes!(concat!("../../../extension/", $path)) as &[u8])),*] };
}
/// Every file of the extension, by its path inside the extension folder.
pub const FILES: &[(&str, &[u8])] = ext_files![
    "manifest.json", "background.js", "content.js", "popup.html", "popup.css", "popup.js", "README.md",
    "icons/16.png", "icons/32.png", "icons/48.png", "icons/128.png",
];

/// The extension's ID, which the manifest's `key` fixes; glintd's `extension_origins` default.
pub const ID: &str = "lnfjipcjcibfhooimndncmjjeebbdmfe";

/// `~/.glint/extension`.
pub fn dir(home: &Path) -> PathBuf {
    home.join(".glint/extension")
}

fn manifest_version(text: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    v["version"].as_str().map(str::to_owned)
}

/// The version of the extension embedded in this `glint` (the release's).
pub fn bundled_version() -> String {
    let manifest = FILES.iter().find(|(p, _)| *p == "manifest.json").map(|(_, b)| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    manifest_version(&manifest).unwrap_or_default()
}

/// The version of the copy in `~/.glint/extension`, if there is one.
pub fn installed_version(home: &Path) -> Option<String> {
    manifest_version(&fs::read_to_string(dir(home).join("manifest.json")).ok()?)
}

fn parse(v: &str) -> Vec<u64> {
    v.trim().split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// What [`sync`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Synced {
    /// There was none; now there is.
    Created,
    /// It was this older version.
    Updated(String),
    /// It is this version or newer (a developer's own build): left alone.
    Current(String),
}

/// Copies the embedded extension to `~/.glint/extension` when it is missing or older.
pub fn sync(home: &Path) -> Result<Synced, String> {
    let bundled = bundled_version();
    let had = installed_version(home);
    if let Some(have) = &had
        && parse(have) >= parse(&bundled)
    {
        return Ok(Synced::Current(have.clone()));
    }
    let to = dir(home);
    let parent = to.parent().ok_or("no parent folder")?;
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let pid = std::process::id();
    let new = parent.join(format!(".extension.glint-new-{pid}"));
    let old = parent.join(format!(".extension.glint-old-{pid}"));
    let _ = fs::remove_dir_all(&new);
    let wrote = (|| -> std::io::Result<()> {
        for (rel, body) in FILES {
            let path = new.join(rel);
            if let Some(d) = path.parent() {
                fs::create_dir_all(d)?;
            }
            fs::write(path, body)?;
        }
        Ok(())
    })();
    if let Err(e) = wrote {
        let _ = fs::remove_dir_all(&new);
        return Err(format!("{}: {e}", new.display()));
    }
    // Two renames: the old folder steps aside, the new one takes its name. A folder cannot be
    // replaced in one rename, but Chrome only reads it when the extension is (re)loaded.
    let moved_aside = to.exists() && fs::rename(&to, &old).is_ok();
    if let Err(e) = fs::rename(&new, &to) {
        if moved_aside {
            let _ = fs::rename(&old, &to);
        }
        let _ = fs::remove_dir_all(&new);
        return Err(format!("{}: {e}", to.display()));
    }
    if moved_aside {
        let _ = fs::remove_dir_all(&old);
    }
    Ok(match had {
        Some(v) => Synced::Updated(v),
        None => Synced::Created,
    })
}

/// A folder that is Glint's extension (its manifest carries Glint's key), so uninstall never
/// removes something else that took the name.
pub fn ours(path: &Path) -> bool {
    let embedded = FILES.iter().find(|(p, _)| *p == "manifest.json").map(|(_, b)| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    let key = |t: &str| serde_json::from_str::<serde_json::Value>(t).ok().and_then(|v| v["key"].as_str().map(str::to_owned));
    fs::read_to_string(path.join("manifest.json")).ok().is_some_and(|t| key(&t).is_some() && key(&t) == key(&embedded))
}

/// The steps to load it, for people and for the window.
pub const STEPS: &str = "Open chrome://extensions, turn on Developer mode, choose Load unpacked and pick this folder. ~/.glint is hidden: on a Mac, press Cmd-Shift-G in the picker and paste the path.";

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let h = std::env::temp_dir().join(format!("glint-ext-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&h);
        fs::create_dir_all(&h).unwrap();
        h
    }

    /// app/release.sh sets the manifest's version with the others; the copy logic compares it.
    #[test]
    fn manifest_version_is_the_release() {
        assert_eq!(bundled_version(), env!("CARGO_PKG_VERSION"));
        let m: serde_json::Value = serde_json::from_slice(FILES[0].1).unwrap();
        assert!(m["key"].is_string(), "the key fixes the ID glintd allows by default");
    }

    /// Every file the extension's pages and manifest name is embedded.
    #[test]
    fn every_file_is_embedded() {
        let names: Vec<&str> = FILES.iter().map(|(p, _)| *p).collect();
        let text = |p: &str| String::from_utf8_lossy(FILES.iter().find(|(n, _)| *n == p).unwrap().1).into_owned();
        let manifest = text("manifest.json") + &text("popup.html") + &text("background.js");
        for referenced in ["background.js", "popup.html", "popup.css", "popup.js", "content.js", "icons/16.png", "icons/32.png", "icons/48.png", "icons/128.png"] {
            assert!(manifest.contains(referenced), "{referenced} is not used any more: drop it from FILES");
            assert!(names.contains(&referenced), "{referenced} is used but not embedded");
        }
    }

    #[test]
    fn copies_when_missing_or_older_and_never_downgrades() {
        let h = home("sync");
        assert_eq!(sync(&h), Ok(Synced::Created));
        let d = dir(&h);
        assert!(ours(&d));
        assert_eq!(fs::read(d.join("icons/128.png")).unwrap(), FILES.iter().find(|(p, _)| *p == "icons/128.png").unwrap().1);
        assert_eq!(sync(&h), Ok(Synced::Current(bundled_version())));

        // An older copy (a file the new one no longer has, too) is replaced as a whole.
        let m = fs::read_to_string(d.join("manifest.json")).unwrap().replacen(&format!("\"version\": \"{}\"", bundled_version()), "\"version\": \"0.0.1\"", 1);
        fs::write(d.join("manifest.json"), m).unwrap();
        fs::write(d.join("gone.js"), "old").unwrap();
        assert_eq!(sync(&h), Ok(Synced::Updated("0.0.1".into())));
        assert_eq!(installed_version(&h), Some(bundled_version()));
        assert!(!d.join("gone.js").exists());
        // Nothing is left beside it.
        let left: Vec<_> = fs::read_dir(h.join(".glint")).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
        assert_eq!(left, vec![std::ffi::OsString::from("extension")]);

        // A newer one (a developer's build) stays.
        let m = fs::read_to_string(d.join("manifest.json")).unwrap().replacen(&format!("\"version\": \"{}\"", bundled_version()), "\"version\": \"99.0.0\"", 1);
        fs::write(d.join("manifest.json"), m).unwrap();
        assert_eq!(sync(&h), Ok(Synced::Current("99.0.0".into())));

        fs::write(h.join("other.json"), "{}").unwrap();
        assert!(!ours(&h));
        let _ = fs::remove_dir_all(&h);
    }
}
