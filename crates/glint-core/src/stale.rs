//! Programs that started before Glint was set up and so run without it: a running process never
//! rereads what setup changed (php-fpm and Apache read their ini at start, Python reads `.pth`
//! files at start, Node reads NODE_OPTIONS from the shell that started it). The terminal then
//! works and the web page or worker records nothing. Found from `ps`, each with the command that
//! restarts it; nothing is restarted for the user.
//!
//! Node is checked exactly, by whether the process's environment loads Glint (`ps -E`). PHP and
//! Python are checked by start time against when setup first covered that language
//! (`~/.glint/setup-times.json`, written by `glint install`; before 0.2.12, the ini file's age).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// One program to restart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stale {
    /// "php-fpm for PHP 8.2", "next dev (pid 4120)".
    pub what: String,
    /// "valet restart", "restart it from a new terminal".
    pub restart: String,
}

/// The file `glint install` keeps first-setup times in: `{"php": 1795900000, "python": …}`.
pub const TIMES: &str = "setup-times.json";

/// When setup first covered `lang` ("php", "python", "node"), if known.
pub fn setup_time(home: &Path, lang: &str) -> Option<SystemTime> {
    let text = std::fs::read_to_string(home.join(".glint").join(TIMES)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v[lang].as_u64().map(|s| UNIX_EPOCH + Duration::from_secs(s))
}

/// Everything on this machine that started before Glint was set up (empty when nothing is, or
/// when `ps` fails).
pub fn find() -> Vec<Stale> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    let Ok(out) = std::process::Command::new("ps").args(["-axo", "pid=,etime=,command="]).output() else { return Vec::new() };
    let ps = String::from_utf8_lossy(&out.stdout);
    let mut found: Vec<Stale> = crate::fpm::stale_since(&ps, SystemTime::now(), setup_time(&home, "php"))
        .into_iter()
        .map(|f| Stale { what: format!("php-fpm for PHP {}", f.version), restart: f.restart })
        .collect();
    let env = |pid: u32| std::process::Command::new("ps").args(["-E", "-ww", "-o", "command=", "-p", &pid.to_string()]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    found.extend(others(&ps, SystemTime::now(), setup_time(&home, "python"), setup_time(&home, "php"), &env, node_set_up(&home)));
    found
}

/// Whether setup gave Node Glint (its SDK copy is there): only then is a Node process without it
/// worth a word.
fn node_set_up(home: &Path) -> bool {
    home.join(".glint/sdk/js/global.mjs").is_file()
}

/// The Node, Python and PHP programs of `ps -axo pid=,etime=,command=` that run without Glint.
/// Pure but for `env`, which gives a process's environment (`ps -E`).
pub fn others(ps: &str, now: SystemTime, python_at: Option<SystemTime>, php_at: Option<SystemTime>, env: &dyn Fn(u32) -> Option<String>, node: bool) -> Vec<Stale> {
    let mut found = Vec::new();
    for line in ps.lines() {
        let mut it = line.split_whitespace();
        let (Some(pid), Some(etime)) = (it.next().and_then(|p| p.parse::<u32>().ok()), it.next()) else { continue };
        let cmd: String = it.collect::<Vec<_>>().join(" ");
        let Some(started) = crate::fpm::elapsed(etime).and_then(|a| now.checked_sub(a)) else { continue };
        let before = |at: Option<SystemTime>| at.is_some_and(|t| started < t);
        if node && let Some((name, restart)) = node_server(&cmd) {
            // Exact: a Node started with Glint has the SDK in its NODE_OPTIONS.
            if env(pid).is_some_and(|e| !e.contains("global.mjs")) {
                found.push(Stale { what: format!("{name} (pid {pid})"), restart: restart.into() });
            }
            continue;
        }
        if let Some(name) = python_server(&cmd)
            && before(python_at)
        {
            let restart = if name == "a Jupyter kernel" { "restart the kernel" } else { "restart it from a new terminal" };
            found.push(Stale { what: format!("{name} (pid {pid})"), restart: restart.into() });
            continue;
        }
        if let Some((name, restart)) = php_server(&cmd)
            && before(php_at)
        {
            let s = Stale { what: name.to_owned(), restart: restart.to_owned() };
            if !found.contains(&s) {
                found.push(s);
            }
        }
    }
    found
}

/// A Node dev server or process manager, by its command line: its name and how to restart it.
fn node_server(cmd: &str) -> Option<(&'static str, &'static str)> {
    let first = cmd.split_whitespace().next().unwrap_or("");
    let node = first.ends_with("/node") || first == "node";
    if cmd.starts_with("PM2 v") && cmd.contains("God Daemon") {
        return Some(("the pm2 daemon", "pm2 update, from a new terminal"));
    }
    if !node {
        return None;
    }
    const DEV: [(&str, &str); 12] = [
        ("next dev", "next dev"),
        ("next-server", "next dev"),
        ("vite", "vite"),
        ("nodemon", "nodemon"),
        ("nuxt dev", "nuxt dev"),
        ("astro dev", "astro dev"),
        ("remix dev", "remix dev"),
        ("react-scripts start", "react-scripts start"),
        ("webpack serve", "webpack serve"),
        ("nest start", "nest start"),
        ("tsx watch", "tsx watch"),
        ("ts-node-dev", "ts-node-dev"),
    ];
    DEV.iter().find(|(pat, _)| cmd.contains(pat)).map(|(_, name)| (*name, "restart it from a new terminal"))
}

/// A long-running Python server or worker, by its command line.
fn python_server(cmd: &str) -> Option<&'static str> {
    const LONG: [(&str, &str); 8] = [
        ("gunicorn", "gunicorn"),
        ("uwsgi", "uwsgi"),
        ("celery", "a Celery worker"),
        ("rq worker", "an RQ worker"),
        ("hypercorn", "hypercorn"),
        ("daphne", "daphne"),
        ("ipykernel_launcher", "a Jupyter kernel"),
        ("uvicorn", "uvicorn"),
    ];
    // `uvicorn --reload` and `runserver` restart their worker on each change, which rereads it.
    if cmd.contains("--reload") {
        return None;
    }
    LONG.iter().find(|(pat, _)| cmd.contains(pat)).map(|(_, name)| *name)
}

/// Apache with mod_php, or a long-running PHP worker, by its command line.
fn php_server(cmd: &str) -> Option<(&'static str, &'static str)> {
    let first = cmd.split_whitespace().next().unwrap_or("");
    if first.ends_with("/httpd") && !cmd.contains("-k stop") {
        let restart = if first.starts_with("/opt/homebrew") || first.starts_with("/usr/local") { "brew services restart httpd" } else { "sudo apachectl restart" };
        return Some(("Apache (httpd)", restart));
    }
    let php = first.ends_with("/php") || first == "php" || first.contains("/php@") || first.ends_with("frankenphp") || first.ends_with("/rr");
    if !php {
        return None;
    }
    const WORKERS: [(&str, &str); 6] = [
        ("queue:work", "a Laravel queue worker"),
        ("horizon", "Laravel Horizon"),
        ("octane:start", "Laravel Octane"),
        ("messenger:consume", "a Symfony Messenger worker"),
        ("rr serve", "RoadRunner"),
        ("frankenphp", "FrankenPHP"),
    ];
    WORKERS.iter().find(|(pat, _)| cmd.contains(pat)).map(|(_, name)| (*name, "restart it from a new terminal"))
}

/// One line for a person or an agent: what to restart and how, or nothing.
pub fn say(list: &[Stale]) -> Option<String> {
    if list.is_empty() {
        return None;
    }
    let items: Vec<String> = list.iter().take(5).map(|s| format!("{} ({})", s.what, s.restart)).collect();
    let more = if list.len() > 5 { format!(" and {} more", list.len() - 5) } else { String::new() };
    Some(format!("started before Glint was set up, so they run without it: {}{more}", items.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_is_checked_by_its_environment_python_and_php_by_start_time() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let setup = Some(now - Duration::from_secs(600)); // ten minutes ago
        let ps = "\
            101 01:00:00 /opt/homebrew/bin/node /app/node_modules/.bin/next dev\n\
            102 01:00:00 node /app/node_modules/.bin/vite\n\
            103 2-00:00:00 /usr/bin/python3 /venv/bin/gunicorn shop.wsgi\n\
            104 02:00 /usr/bin/python3 /venv/bin/celery -A shop worker\n\
            105 01:00:00 /venv/bin/python -m uvicorn app:app --reload\n\
            106 3-00:00:00 /opt/homebrew/opt/httpd/bin/httpd -D FOREGROUND\n\
            107 05:00:00 php artisan queue:work\n\
            108 05:00:00 PM2 v5.3.0: God Daemon (/Users/me/.pm2)\n\
            109 05:00:00 /bin/zsh -l";
        // vite (102) was started from a shell that has Glint; next dev (101) and pm2 were not.
        let env = |pid: u32| Some(if pid == 102 { "node vite NODE_OPTIONS=--import=/Users/me/.glint/sdk/js/global.mjs".into() } else { "node x PATH=/bin".into() });
        let got = others(ps, now, setup, setup, &env, true);
        let names: Vec<&str> = got.iter().map(|s| s.what.as_str()).collect();
        assert_eq!(names, ["next dev (pid 101)", "gunicorn (pid 103)", "Apache (httpd)", "a Laravel queue worker", "the pm2 daemon (pid 108)"], "{got:?}");
        assert_eq!(got[2].restart, "brew services restart httpd");
        assert_eq!(got[4].restart, "pm2 update, from a new terminal");
        // The Celery worker started after setup; uvicorn --reload rereads on each change.
        assert!(!names.iter().any(|n| n.contains("Celery") || n.contains("uvicorn")));
        // Without a setup time nothing is guessed for Python and PHP; without Node set up, nothing for Node.
        assert!(others(ps, now, None, None, &env, false).is_empty());
        assert!(say(&got).unwrap().starts_with("started before Glint was set up, so they run without it: next dev (pid 101) (restart it from a new terminal); "));
    }
}
