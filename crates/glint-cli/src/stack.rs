//! Reading an error and its stack out of text a program printed or logged: a Python traceback,
//! a JavaScript `Error: …` with `at` lines, a PHP `#0 file(line)` trace, a Java or Kotlin trace.
//! Pure functions, no I/O.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

static PY_FRAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^\s*File "([^"]+)", line (\d+)(?:, in (.+))?"#).expect("regex"));
static JS_FRAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*at (?:(.+?) \()?(?:file://)?([^()\s]+?):(\d+)(?::(\d+))?\)?\s*$").expect("regex"));
static PHP_FRAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*#\d+ (/[^(]+)\((\d+)\): (.+)$").expect("regex"));
static JAVA_FRAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*at ([\w$.<>]+)\(([\w$]+\.\w+):(\d+)\)").expect("regex"));
/// pytest's short traceback line: `tests/test_cart.py:13: AssertionError`.
static PYTEST_FRAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([\w./\\-]+\.py):(\d+): \w+").expect("regex"));
static PHP_AT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" in (/\S+?)(?::|\son line )(\d+)").expect("regex"));
static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:[\w.$\\]+\.)?(?:[\w$\\]+\\)?([A-Z][\w$]*(?:Error|Exception|Failure|Panic)|Error|AssertionError)(?: \[[A-Z_]+\])?: ?(.*)$").expect("regex"));

/// An exception found in text: class, message and frames (innermost first, like the SDKs).
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub class: String,
    pub message: String,
    pub frames: Vec<Value>,
}

impl Parsed {
    pub fn payload(&self) -> Value {
        json!({ "class": self.class, "message": self.message, "frames": self.frames })
    }

    /// The innermost frame outside libraries, for `origin`.
    pub fn site(&self) -> Option<&Value> {
        self.frames.iter().find(|f| f.get("vendor").is_none()).or_else(|| self.frames.first())
    }
}

fn vendor(file: &str) -> bool {
    file.starts_with("node:")
        || ["/node_modules/", "/site-packages/", "/dist-packages/", "/vendor/", "/lib/python", "internal/"].iter().any(|p| file.contains(p))
}

fn frame(file: &str, line: &str, col: Option<&str>, func: Option<&str>) -> Value {
    let mut f = json!({ "file": file, "line": line.parse::<u64>().unwrap_or(0) });
    if let Some(c) = col.and_then(|c| c.parse::<u64>().ok()) {
        f["col"] = json!(c);
    }
    if let Some(func) = func.map(str::trim).filter(|s| !s.is_empty() && *s != "<module>") {
        f["fn"] = json!(func);
    }
    if vendor(file) {
        f["vendor"] = json!(true);
    }
    f
}

/// The frames in `text`, innermost first.
pub fn frames(text: &str) -> Vec<Value> {
    let mut py = Vec::new();
    let mut other = Vec::new();
    for line in text.lines() {
        if let Some(c) = PY_FRAME.captures(line) {
            py.push(frame(&c[1], &c[2], None, c.get(3).map(|m| m.as_str())));
        } else if let Some(c) = JAVA_FRAME.captures(line) {
            other.push(frame(&c[2], &c[3], None, Some(&c[1])));
        } else if let Some(c) = JS_FRAME.captures(line) {
            other.push(frame(&c[2], &c[3], c.get(4).map(|m| m.as_str()), c.get(1).map(|m| m.as_str())));
        } else if let Some(c) = PHP_FRAME.captures(line) {
            other.push(frame(&c[1], &c[2], None, Some(&c[3])));
        } else if let Some(c) = PYTEST_FRAME.captures(line) {
            py.push(frame(&c[1], &c[2], None, None));
        }
    }
    // A Python traceback lists the outermost call first.
    py.reverse();
    py.extend(other);
    py
}

/// An exception in `text`, when it has one: a `Class: message` line (the last one, for a Python
/// traceback, which ends with it) and its frames.
pub fn parse(text: &str) -> Option<Parsed> {
    let lines: Vec<&str> = text.lines().collect();
    let python = lines.iter().any(|l| l.trim_start().starts_with("Traceback (most recent call last)"));
    let head = if python { lines.iter().rev().find_map(|l| head(l)) } else { lines.iter().find_map(|l| head(l)) };
    let mut frames = frames(text);
    // PHP: "PHP Fatal error:  Uncaught Exception: boom in /app/x.php:12"
    if frames.is_empty()
        && let Some(c) = PHP_AT.captures(text)
    {
        frames.push(frame(&c[1], &c[2], None, None));
    }
    let (class, message) = head?;
    Some(Parsed { class, message, frames })
}

/// Whether `line` starts an exception: `KeyError: 'sku'`, `TypeError: …`.
pub fn is_head(line: &str) -> bool {
    head(line).is_some()
}

fn head(line: &str) -> Option<(String, String)> {
    let l = line.trim();
    if l.starts_with("at ") || l.starts_with("File \"") {
        return None;
    }
    // "PHP Fatal error:  Uncaught RuntimeException: boom in /x.php:3"
    let l = l.split_once("Uncaught ").map_or(l, |(_, r)| r);
    let c = HEAD.captures(l)?;
    let class = l[..c.get(2).map_or(l.len(), |m| m.start())].trim().trim_end_matches(':').trim();
    let class = class.split(" [").next().unwrap_or(class);
    let message = c[2].trim();
    let message = PHP_AT.find(message).map_or(message, |m| &message[..m.start()]);
    Some((class.to_owned(), message.chars().take(2000).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_traceback() {
        let t = "Traceback (most recent call last):\n  File \"/app/main.py\", line 9, in <module>\n    run()\n  File \"/app/cart.py\", line 3, in run\n    x['sku']\nKeyError: 'sku'";
        let p = parse(t).unwrap();
        assert_eq!((p.class.as_str(), p.message.as_str()), ("KeyError", "'sku'"));
        assert_eq!(p.frames[0]["file"], "/app/cart.py");
        assert_eq!(p.frames[0]["line"], 3);
        assert_eq!(p.frames[0]["fn"], "run");
    }

    #[test]
    fn javascript_stack() {
        let t = "TypeError: Cannot read properties of undefined (reading 'id')\n    at save (/app/src/store.js:12:7)\n    at /app/node_modules/x/index.js:1:1\n    at node:internal/process/task_queues:95:5";
        let p = parse(t).unwrap();
        assert_eq!(p.class, "TypeError");
        assert_eq!(p.frames.len(), 3);
        assert_eq!(p.frames[0]["fn"], "save");
        assert_eq!(p.frames[0]["col"], 7);
        assert_eq!(p.frames[1]["vendor"], true);
        assert_eq!(p.site().unwrap()["file"], "/app/src/store.js");
    }

    #[test]
    fn php_and_java() {
        let p = parse("PHP Fatal error:  Uncaught RuntimeException: no stock in /app/Cart.php:41\nStack trace:\n#0 /app/index.php(7): Cart->add()\n#1 {main}").unwrap();
        assert_eq!((p.class.as_str(), p.message.as_str()), ("RuntimeException", "no stock"));
        assert_eq!(p.frames[0]["file"], "/app/index.php");
        let p = parse("java.lang.IllegalStateException: closed\n\tat com.shop.Cart.add(Cart.java:41)").unwrap();
        assert_eq!(p.class, "java.lang.IllegalStateException");
        assert_eq!(p.frames[0]["file"], "Cart.java");
        let p = parse("[2026-11-28 10:00:01] ERROR Payment failed: card declined");
        assert!(p.is_none());
    }
}
