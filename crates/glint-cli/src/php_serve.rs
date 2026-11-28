//! `glint php-serve`: PHP's built-in server (`php -S`) that reports to Glint even with a router
//! script. PHP never runs `auto_prepend_file` for a router script, so `php -S host:port router.php`
//! (php-shop's old check, many small apps, Slim and similar front controllers) recorded nothing:
//! the global `glint()` and the uncaught-error handler were never loaded. This runs the same
//! server with a small wrapper router that loads them first and then hands the request to yours,
//! returning what it returns (so `return false;` still serves the file as-is).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// Options of `php -S` that take a value: never the router.
const WITH_VALUE: &[&str] = &["-t", "-d", "-c", "-S", "-z"];

/// What the arguments say.
#[derive(Debug, PartialEq)]
pub struct Plan {
    /// Address to listen on.
    pub addr: String,
    /// Everything else to pass to php, in order, without the address and router.
    pub flags: Vec<String>,
    /// The router script, when one was given.
    pub router: Option<String>,
}

/// `glint php-serve [-S] <host:port> [php options] [router.php]`, like `php -S`.
pub fn plan(args: &[String]) -> Plan {
    let mut addr = None;
    let mut flags = Vec::new();
    let mut positional = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "-S" {
            addr = args.get(i + 1).cloned();
            i += 2;
            continue;
        }
        if WITH_VALUE.contains(&a.as_str()) {
            flags.push(a.clone());
            if let Some(v) = args.get(i + 1) {
                flags.push(v.clone());
            }
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            flags.push(a.clone());
        } else {
            positional.push(a.clone());
        }
        i += 1;
    }
    let mut router = None;
    if positional.last().is_some_and(|p| p.ends_with(".php")) {
        router = positional.pop();
    }
    if addr.is_none() && !positional.is_empty() {
        addr = Some(positional.remove(0));
    }
    flags.extend(positional);
    Plan { addr: addr.unwrap_or_else(|| "127.0.0.1:8000".into()), flags, router }
}

/// A PHP single-quoted string.
fn php_str(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// The wrapper router: Glint first (PHP's configured prepend, which `glint install` points at
/// Glint, else the SDK `glint install` wrote), then the app's router.
pub fn wrapper(router: &Path, sdk: &Path) -> String {
    let r = php_str(&router.display().to_string());
    let sdk = php_str(&sdk.display().to_string());
    format!(
        "<?php\n// Written by `glint php-serve` for this server only; removed when it stops.\n\
         // PHP's built-in server skips auto_prepend_file for a router script, so load Glint here.\n\
         $_SERVER['SCRIPT_FILENAME'] = {r};\n\
         $__glint = (string) ini_get('auto_prepend_file');\n\
         if ($__glint === '' || !is_file($__glint)) {{\n    $__glint = {sdk};\n}}\n\
         if (is_file($__glint)) {{\n    include_once $__glint;\n}}\n\
         unset($__glint);\n\
         return require {r};\n"
    )
}

pub fn run(args: &[String]) -> ExitCode {
    let p = plan(args);
    let php = std::env::var("GLINT_PHP").unwrap_or_else(|_| "php".into());
    let mut cmd = Command::new(&php);
    cmd.arg("-S").arg(&p.addr).args(&p.flags);
    let mut written: Option<PathBuf> = None;
    if let Some(router) = &p.router {
        let abs = std::fs::canonicalize(router).unwrap_or_else(|_| PathBuf::from(router));
        if !abs.is_file() {
            eprintln!("glint: no router script at {router}");
            return ExitCode::from(2);
        }
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let sdk = home.join(".glint/sdk/php/autoload.php");
        let file = std::env::temp_dir().join(format!("glint-php-serve-{}.php", std::process::id()));
        if let Err(e) = std::fs::write(&file, wrapper(&abs, &sdk)) {
            eprintln!("glint: cannot write the wrapper router {}: {e}", file.display());
            return ExitCode::from(2);
        }
        cmd.arg(&file);
        written = Some(file);
    }
    let status = cmd.status();
    if let Some(f) = written {
        let _ = std::fs::remove_file(f);
    }
    match status {
        Ok(s) => s.code().and_then(|c| u8::try_from(c).ok()).map_or(ExitCode::FAILURE, ExitCode::from),
        Err(e) => {
            eprintln!("glint: cannot run {php}: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn reads_php_s_arguments() {
        assert_eq!(plan(&v(&["localhost:8000", "router.php"])), Plan { addr: "localhost:8000".into(), flags: vec![], router: Some("router.php".into()) });
        assert_eq!(
            plan(&v(&["-S", "0.0.0.0:9", "-t", "public", "-d", "display_errors=1", "public/index.php"])),
            Plan { addr: "0.0.0.0:9".into(), flags: v(&["-t", "public", "-d", "display_errors=1"]), router: Some("public/index.php".into()) }
        );
        assert_eq!(plan(&v(&["-t", "x.php"])), Plan { addr: "127.0.0.1:8000".into(), flags: v(&["-t", "x.php"]), router: None }, "a docroot is no router");
        assert_eq!(plan(&v(&["127.0.0.1:1"])).router, None);
    }

    #[test]
    fn the_wrapper_loads_glint_then_returns_what_the_router_returns() {
        let w = wrapper(Path::new("/srv/o'neil/router.php"), Path::new("/h/.glint/sdk/php/autoload.php"));
        assert!(w.contains("return require '/srv/o\\'neil/router.php';"), "{w}");
        assert!(w.contains("ini_get('auto_prepend_file')") && w.contains("include_once $__glint;"), "{w}");
    }

    /// With PHP on this machine: a router script's request runs Glint's prepend once, and a
    /// router that returns false still lets PHP serve the file (with the prepend, once).
    #[test]
    fn a_router_script_runs_the_prepend_once() {
        let Ok(out) = Command::new("php").arg("-v").output() else { return };
        if !out.status.success() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("glint-php-serve-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("log");
        std::fs::write(
            dir.join("pre.php"),
            format!(
                "<?php\nif (defined('GLINT_T')) {{ return; }}\ndefine('GLINT_T', 1);\nfile_put_contents({}, \"prepend\\n\", FILE_APPEND);\n",
                php_str(&log.display().to_string())
            ),
        )
        .unwrap();
        std::fs::write(dir.join("router.php"), "<?php if (str_ends_with($_SERVER['REQUEST_URI'], '.php')) return false; echo 'routed';").unwrap();
        std::fs::write(dir.join("page.php"), "<?php echo 'page';").unwrap();
        let wrapper_file = dir.join("wrap.php");
        std::fs::write(&wrapper_file, wrapper(&dir.join("router.php"), Path::new("/nonexistent"))).unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut child = Command::new("php")
            .args(["-n", "-d", &format!("auto_prepend_file={}", dir.join("pre.php").display()), "-S", &format!("127.0.0.1:{port}")])
            .arg(&wrapper_file)
            .current_dir(&dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let get = |path: &str| {
            for _ in 0..50 {
                if let Ok(r) = ureq::get(&format!("http://127.0.0.1:{port}{path}")).call() {
                    return r.into_string().unwrap();
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            panic!("php -S did not answer");
        };
        assert_eq!(get("/x"), "routed");
        assert_eq!(get("/page.php"), "page");
        let _ = child.kill();
        let _ = child.wait();
        let lines = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(lines.lines().count(), 2, "once per request: {lines:?}");
    }
}
