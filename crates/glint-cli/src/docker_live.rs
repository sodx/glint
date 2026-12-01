//! `glint docker --live <container>`: Glint for PHP in a container that is already running, when
//! its compose file cannot be edited or the container cannot be recreated (a wrapper tool writes
//! the compose files, recreating needs a login). `--undo` takes it out again.
//!
//! It copies the SDKs into the container (`/opt/.glint/sdk`), writes a small prepend file
//! (`/opt/.glint/live.php`) that sets `GLINT_URL`, `GLINT_PROJECT` and `GLINT_PATH_MAP` unless the
//! environment already has them and then loads the SDK, points `auto_prepend_file` at it from an
//! ini file in every PHP ini folder the container has, and reloads Apache (mod_php) or php-fpm
//! gracefully. Setting the variables in PHP itself works the same for Apache, php-fpm and the CLI,
//! so no server config is touched. What it wrote is recorded in `~/.glint/docker-live.json`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::docker::{MOUNT, write_kit};

const ROOT: &str = "/opt/.glint";
const PREPEND: &str = "/opt/.glint/live.php";
const INI_NAME: &str = "99-glint.ini";

pub struct Args {
    pub container: String,
    pub undo: bool,
    /// `container:host` pairs, comma-separated; default: the container's bind mounts.
    pub path_map: Option<String>,
    pub project: Option<String>,
    /// The project folder on this machine, for the project name.
    pub dir: PathBuf,
    pub home: PathBuf,
    pub port: u16,
}

/// What the probe found inside the container.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Probe {
    /// PHP's ini folders: the CLI's scan folder and, on Debian-style installs, each SAPI's.
    pub ini_dirs: Vec<String>,
    /// The Apache parent process, if Apache runs.
    pub apache: Option<u32>,
    pub apachectl: Option<String>,
    /// The php-fpm master process, if php-fpm runs.
    pub fpm: Option<u32>,
}

/// One shell script, so the container is asked once. Prints `key=value` lines.
const PROBE: &str = r#"
php --ini 2>/dev/null | sed -n 's/^Scan for additional .ini files in: *//p' | tr ':' '\n' | sed '/^(none)$/d;/^$/d;s/^/ini=/'
for d in /etc/php/*/*/conf.d /etc/php[0-9]*/conf.d; do [ -d "$d" ] && echo "ini=$d"; done
for p in /proc/[0-9]*; do
  c=$(cat "$p/comm" 2>/dev/null) || continue
  case "$c" in
    apache2|httpd) echo "apache=${p#/proc/}" ;;
    php-fpm*) tr '\0' ' ' < "$p/cmdline" 2>/dev/null | grep -q 'master process' && echo "fpm=${p#/proc/}" ;;
  esac
done
for c in apache2ctl apachectl; do command -v "$c" >/dev/null 2>&1 && { echo "apachectl=$(command -v "$c")"; break; }; done
"#;

pub fn parse_probe(text: &str) -> Probe {
    let mut p = Probe::default();
    for line in text.lines() {
        let Some((k, v)) = line.trim().split_once('=') else { continue };
        let v = v.trim();
        match k {
            // Debian-style installs have one folder per SAPI (cli, apache2, fpm): all of them.
            "ini" if !v.is_empty() && !p.ini_dirs.iter().any(|d| d == v) => p.ini_dirs.push(v.to_owned()),
            // The parent has the lowest pid (it starts the workers).
            "apache" => {
                if let Ok(n) = v.parse::<u32>() {
                    p.apache = Some(p.apache.map_or(n, |o| o.min(n)));
                }
            }
            "fpm" => p.fpm = v.parse().ok().or(p.fpm),
            "apachectl" if !v.is_empty() => p.apachectl = Some(v.to_owned()),
            _ => {}
        }
    }
    p
}

/// `docker inspect` of one container → `container:host` pairs of its bind-mounted folders, so
/// frames of every mounted plugin and theme point at the files on this machine.
pub fn path_map_from_inspect(inspect: &serde_json::Value) -> Option<String> {
    let mounts = inspect.get(0).unwrap_or(inspect).get("Mounts")?.as_array()?;
    let pairs: Vec<String> = mounts
        .iter()
        .filter(|m| m.get("Type").and_then(|t| t.as_str()) == Some("bind"))
        .filter_map(|m| Some((m.get("Destination")?.as_str()?, m.get("Source")?.as_str()?)))
        // A socket or a single file (docker.sock, php.ini) is no code folder.
        .filter(|(d, s)| !d.ends_with(".sock") && !s.ends_with(".sock") && Path::new(s).extension().is_none())
        .filter(|(d, _)| *d != "/" && !d.starts_with(ROOT))
        .map(|(d, s)| format!("{d}:{s}"))
        .collect();
    (!pairs.is_empty()).then(|| pairs.join(","))
}

fn php_str(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// The prepend file: PHP-5-safe, sets what the environment does not already say, loads the SDK
/// only if it is still there.
pub fn prepend_php(vars: &[(&str, String)]) -> String {
    let mut o = String::from("<?php\n// Written by `glint docker --live`; `glint docker --live <container> --undo` removes it.\n");
    o.push_str("foreach (array(");
    o.push_str(&vars.iter().map(|(k, v)| format!("{} => {}", php_str(k), php_str(v))).collect::<Vec<_>>().join(", "));
    o.push_str(") as $k => $v) {\n    if (getenv($k) === false && !isset($_SERVER[$k])) {\n        putenv($k . '=' . $v);\n    }\n}\n");
    o.push_str(&format!("if (is_file('{MOUNT}/php/autoload.php')) {{\n    include_once '{MOUNT}/php/autoload.php';\n}}\n"));
    o
}

pub fn ini_body() -> String {
    format!("; Written by `glint docker --live`.\nauto_prepend_file=\"{PREPEND}\"\n")
}

/// What `--undo` needs, in `~/.glint/docker-live.json`: per container id, its name and the
/// files written outside `/opt/.glint` (`{"<id>": {"name": "web", "files": ["…/99-glint.ini"]}}`).
type Record = serde_json::Map<String, serde_json::Value>;

fn record_path(home: &Path) -> PathBuf {
    home.join(".glint/docker-live.json")
}

fn load_record(home: &Path) -> Record {
    std::fs::read_to_string(record_path(home)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_record(home: &Path, r: &Record) -> Result<(), String> {
    let p = record_path(home);
    let text = serde_json::to_string_pretty(r).map_err(|e| e.to_string())?;
    std::fs::write(&p, text).map_err(|e| format!("writing {}: {e}", p.display()))
}

fn docker(args: &[&str]) -> Result<String, String> {
    let out = Command::new("docker").args(args).output().map_err(|e| format!("running docker: {e} (is Docker installed and on PATH?)"))?;
    if !out.status.success() {
        return Err(format!("docker {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Runs a shell script in the container as root, `stdin` fed to it.
fn exec(container: &str, script: &str, stdin: Option<&str>) -> Result<String, String> {
    let mut child = Command::new("docker")
        .args(["exec", "-i", "-u", "0", container, "sh", "-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("running docker: {e}"))?;
    if let Some(mut w) = child.stdin.take() {
        let _ = w.write_all(stdin.unwrap_or("").as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("in {container}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Graceful reloads: running requests finish, new ones read the new ini.
fn reload(container: &str, p: &Probe) -> Vec<String> {
    let mut done = Vec::new();
    if let Some(pid) = p.apache {
        let cmd = match &p.apachectl {
            Some(ctl) => format!("{} -k graceful", sh(ctl)),
            None => format!("kill -USR1 {pid}"),
        };
        match exec(container, &cmd, None) {
            Ok(_) => done.push("Apache reloaded".to_owned()),
            Err(e) => done.push(format!("Apache not reloaded ({e}); restart it to load Glint")),
        }
    }
    if let Some(pid) = p.fpm {
        match exec(container, &format!("kill -USR2 {pid}"), None) {
            Ok(_) => done.push("php-fpm reloaded".to_owned()),
            Err(e) => done.push(format!("php-fpm not reloaded ({e}); restart it to load Glint")),
        }
    }
    if done.is_empty() {
        done.push("no Apache or php-fpm running: new PHP processes load Glint; restart long-running workers".to_owned());
    }
    done
}

pub fn run(a: &Args) -> Result<(), String> {
    let inspect: serde_json::Value = serde_json::from_str(&docker(&["inspect", &a.container])?).map_err(|e| format!("docker inspect: {e}"))?;
    let first = inspect.get(0).ok_or_else(|| format!("no container `{}`", a.container))?;
    let id = first.get("Id").and_then(|v| v.as_str()).unwrap_or(&a.container).to_owned();
    if first.pointer("/State/Running").and_then(serde_json::Value::as_bool) != Some(true) {
        return Err(format!("container `{}` is not running", a.container));
    }
    let probe = parse_probe(&exec(&a.container, PROBE, None)?);
    if a.undo {
        return undo(a, &id, &probe);
    }
    if probe.ini_dirs.is_empty() {
        return Err(format!(
            "no PHP ini folder in `{}` (php --ini shows no scan folder). Add `auto_prepend_file={PREPEND}` to its php.ini by hand after this, or use `glint docker` and recreate it",
            a.container
        ));
    }
    let kit = a.home.join(".glint/sdk/container");
    write_kit(&kit, MOUNT)?;
    exec(&a.container, &format!("mkdir -p {MOUNT}"), None)?;
    docker(&["cp", &format!("{}/.", kit.display()), &format!("{}:{MOUNT}", a.container)])?;

    let map = a.path_map.clone().or_else(|| path_map_from_inspect(&inspect));
    let project = a.project.clone().unwrap_or_else(|| crate::docker::project_name(&a.dir));
    let mut vars = vec![("GLINT_URL", format!("http://host.docker.internal:{}", a.port)), ("GLINT_PROJECT", project.clone())];
    if let Some(m) = &map {
        vars.push(("GLINT_PATH_MAP", m.clone()));
    }
    exec(&a.container, &format!("cat > {PREPEND}"), Some(&prepend_php(&vars)))?;
    let mut files = Vec::new();
    for d in &probe.ini_dirs {
        let f = format!("{d}/{INI_NAME}");
        exec(&a.container, &format!("cat > {}", sh(&f)), Some(&ini_body()))?;
        files.push(f);
    }
    let mut rec = load_record(&a.home);
    let name = first.get("Name").and_then(|v| v.as_str()).unwrap_or(&a.container).trim_start_matches('/').to_owned();
    rec.insert(id, serde_json::json!({ "name": name, "files": files }));
    save_record(&a.home, &rec)?;

    println!("glint: Glint is in {name} (PHP), project `{project}`.");
    for f in &files {
        println!("  wrote {f}");
    }
    println!("  path map: {}", map.as_deref().unwrap_or("none (no bind mounts; pass --path-map container:host)"));
    for r in reload(&a.container, &probe) {
        println!("  {r}");
    }
    println!("  Undo: glint docker --live {} --undo. Recreating the container also removes it.", a.container);
    if cfg!(target_os = "linux") {
        println!("  On Linux, let glintd take events from the Docker bridge: remote_addr = \"172.17.0.1:{}\" in ~/.glint/config.toml.", a.port);
    }
    Ok(())
}

fn undo(a: &Args, id: &str, probe: &Probe) -> Result<(), String> {
    let mut rec = load_record(&a.home);
    let written = rec.remove(id);
    // Files the record names, and the ini this command writes in every ini folder, in case the
    // record was lost.
    let mut files: Vec<String> = written
        .and_then(|w| w.get("files").and_then(|f| f.as_array()).map(|f| f.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()))
        .unwrap_or_default();
    for d in &probe.ini_dirs {
        let f = format!("{d}/{INI_NAME}");
        if !files.contains(&f) {
            files.push(f);
        }
    }
    // Only an ini this command wrote: the image may have its own 99-glint.ini from `glint docker`.
    for f in &files {
        exec(&a.container, &format!("grep -q 'glint docker --live' {0} 2>/dev/null && rm -f {0}; true", sh(f)), None)?;
    }
    exec(&a.container, &format!("rm -rf {ROOT}"), None)?;
    save_record(&a.home, &rec)?;
    println!("glint: Glint removed from {}.", a.container);
    for r in reload(&a.container, probe) {
        println!("  {r}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_of_apache_and_fpm_images() {
        let apache = "ini=/usr/local/etc/php/conf.d\napache=1\napache=17\napache=18\napachectl=/usr/sbin/apache2ctl\n";
        assert_eq!(parse_probe(apache), Probe { ini_dirs: vec!["/usr/local/etc/php/conf.d".into()], apache: Some(1), apachectl: Some("/usr/sbin/apache2ctl".into()), fpm: None });
        let debian = "ini=/etc/php/8.4/cli/conf.d\nini=/etc/php/8.4/cli/conf.d\nini=/etc/php/8.4/fpm/conf.d\nfpm=7\n";
        let p = parse_probe(debian);
        assert_eq!(p.ini_dirs, vec!["/etc/php/8.4/cli/conf.d", "/etc/php/8.4/fpm/conf.d"]);
        assert_eq!((p.fpm, p.apache), (Some(7), None));
        assert_eq!(parse_probe(""), Probe::default());
    }

    #[test]
    fn path_map_from_bind_mounts() {
        let inspect = serde_json::json!([{ "Mounts": [
            { "Type": "bind", "Source": "/Users/me/site", "Destination": "/var/www/html" },
            { "Type": "bind", "Source": "/Users/me/plugin", "Destination": "/var/www/html/wp-content/plugins/plugin" },
            { "Type": "bind", "Source": "/var/run/docker.sock", "Destination": "/var/run/docker.sock" },
            { "Type": "bind", "Source": "/Users/me/php.ini", "Destination": "/usr/local/etc/php/php.ini" },
            { "Type": "volume", "Source": "/var/lib/docker/volumes/db/_data", "Destination": "/var/lib/mysql" }
        ]}]);
        assert_eq!(path_map_from_inspect(&inspect).as_deref(), Some("/var/www/html:/Users/me/site,/var/www/html/wp-content/plugins/plugin:/Users/me/plugin"));
        assert_eq!(path_map_from_inspect(&serde_json::json!([{ "Mounts": [] }])), None);
    }

    #[test]
    fn prepend_sets_only_what_is_missing() {
        let php = prepend_php(&[("GLINT_PROJECT", "it's".into()), ("GLINT_PATH_MAP", "/var/www/html:/Users/me/site".into())]);
        assert!(php.contains(r"'GLINT_PROJECT' => 'it\'s'"));
        assert!(php.contains("getenv($k) === false && !isset($_SERVER[$k])"));
        assert!(php.contains("include_once '/opt/.glint/sdk/php/autoload.php'"));
        assert!(!php.contains("[]"), "PHP 5 has no short arrays everywhere");
        assert!(ini_body().contains("auto_prepend_file=\"/opt/.glint/live.php\""));
    }
}
