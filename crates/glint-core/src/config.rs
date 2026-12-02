//! Glint's settings: `~/.glint/config.toml` (or the file `GLINT_CONFIG` names), each value
//! overridable by an environment variable. glintd reads them at start and changes them live from
//! the Settings page (`PUT /v1/settings`); `glint hook` reads the agent switches from the file.
//!
//! The file is plain `key = value` lines (a TOML subset: numbers, booleans, "strings", one-line
//! arrays of strings; `#` comments), so it stays easy to edit by hand too.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Events older than this many days are deleted; 0 keeps them.
    pub keep_days: u32,
    /// At most this many events are kept, the oldest go first; 0 means no cap.
    pub max_events: u64,
    /// The database is kept under this many bytes, the oldest events go first; 0 means no cap.
    pub max_db_bytes: u64,
    /// Where files open; empty: the first installed editor.
    pub editor: String,
    /// Coding agents hear about new failures with each prompt.
    pub agent_context: bool,
    /// A coding agent that wants to stop while programs failed is sent back once.
    pub stop_guard: bool,
    /// Record crashes of system tools (Homebrew, `/usr`, interpreter installations) too.
    #[serde(default)]
    pub system_crashes: bool,
    /// Secrets are replaced before events are stored (see `redact.rs`).
    pub redact: bool,
    /// Extra key names whose values are secret.
    pub redact_keys: Vec<String>,
    /// Extra regular expressions for secret values.
    pub redact_patterns: Vec<String>,
    /// Keys whose values are never redacted.
    pub redact_allow: Vec<String>,
    pub addr: String,
    pub otlp_addr: String,
    /// A second listener for containers and other machines (`off`): it takes events and
    /// nothing else, so whoever reaches it can write events but not read them.
    pub remote_addr: String,
    /// Dev sites with their own host names whose pages may send events from the browser script,
    /// besides localhost, `*.localhost` and `*.test`: `*.ddev.site`, `https://*.local.example.com`.
    #[serde(default)]
    pub browser_origins: Vec<String>,
    /// Browser extensions that may send events (and nothing else) on behalf of the pages they
    /// carry the browser script to: `chrome-extension://<id>`. Default: Glint's own (ADR 0009).
    #[serde(default = "default_extension_origins")]
    pub extension_origins: Vec<String>,
    pub db: String,
    /// The window's layout: `answer` (Answer first, the default) or `classic` (a sidebar of entry
    /// types, a table per type, a page per entry). Stored here so the app window and a browser tab
    /// agree; glintd runs per OS account, so it is per user.
    #[serde(rename = "ui.layout", default = "default_layout")]
    pub ui_layout: String,
}

fn default_layout() -> String {
    "answer".into()
}

/// The layouts the window knows (`ui.layout`).
pub const LAYOUTS: &[&str] = &["answer", "classic"];

impl Default for Settings {
    fn default() -> Self {
        Self {
            keep_days: 7,
            max_events: 100_000,
            max_db_bytes: 500 * MB,
            editor: String::new(),
            agent_context: true,
            stop_guard: true,
            system_crashes: false,
            redact: true,
            redact_keys: Vec::new(),
            redact_patterns: Vec::new(),
            redact_allow: Vec::new(),
            addr: "127.0.0.1:23600".into(),
            otlp_addr: "127.0.0.1:4318".into(),
            remote_addr: "off".into(),
            browser_origins: Vec::new(),
            extension_origins: default_extension_origins(),
            db: "~/.glint/glint.db".into(),
            ui_layout: default_layout(),
        }
    }
}

/// Key, environment variable, and whether a change needs a restart of glintd.
pub const KEYS: &[(&str, &str, bool)] = &[
    ("keep_days", "GLINT_KEEP_DAYS", false),
    ("max_events", "GLINT_MAX_EVENTS", false),
    ("max_db_bytes", "GLINT_MAX_DB_BYTES", false),
    ("editor", "GLINT_EDITOR", false),
    ("agent_context", "GLINT_AGENT_CONTEXT", false),
    ("stop_guard", "GLINT_STOP_GUARD", false),
    ("system_crashes", "GLINT_SYSTEM_CRASHES", false),
    ("redact", "GLINT_REDACT", false),
    ("redact_keys", "GLINT_REDACT_KEYS", false),
    ("redact_patterns", "GLINT_REDACT_PATTERNS", false),
    ("redact_allow", "GLINT_REDACT_ALLOW", false),
    ("addr", "GLINT_ADDR", true),
    ("otlp_addr", "GLINT_OTLP_ADDR", true),
    ("remote_addr", "GLINT_REMOTE_ADDR", true),
    ("browser_origins", "GLINT_BROWSER_ORIGINS", false),
    ("extension_origins", "GLINT_EXTENSION_ORIGINS", false),
    ("db", "GLINT_DB", true),
    ("ui.layout", "GLINT_UI_LAYOUT", false),
];

const MB: u64 = 1024 * 1024;

/// The origin of Glint's Chrome extension (`extension/`): its manifest's `key` fixes the ID.
pub const GLINT_EXTENSION_ORIGIN: &str = "chrome-extension://lnfjipcjcibfhooimndncmjjeebbdmfe";

fn default_extension_origins() -> Vec<String> {
    vec![GLINT_EXTENSION_ORIGIN.to_owned()]
}

/// A size: plain bytes, or with a unit (`500MB`, `2 GB`, `800k`; powers of 1024).
fn parse_bytes(v: &str) -> Option<u64> {
    let v = v.trim().to_ascii_lowercase();
    let digits = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
    let n: u64 = v[..digits].parse().ok()?;
    let mult = match v[digits..].trim().trim_end_matches('b').trim_end_matches('i') {
        "" => 1,
        "k" => 1024,
        "m" => MB,
        "g" => 1024 * MB,
        _ => return None,
    };
    n.checked_mul(mult)
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

pub fn path() -> Option<PathBuf> {
    std::env::var_os("GLINT_CONFIG").map(PathBuf::from).or_else(|| home().map(|h| h.join(".glint/config.toml")))
}

/// `~/x` → the home directory joined with `x`.
pub fn expand(p: &str) -> PathBuf {
    match (p.strip_prefix("~/"), home()) {
        (Some(rest), Some(h)) => h.join(rest),
        _ => PathBuf::from(p),
    }
}

/// The line without its `#` comment; a `#` inside quotes stays.
fn strip_comment(l: &str) -> &str {
    let mut quote = None;
    let mut escaped = false;
    for (i, c) in l.char_indices() {
        match (quote, c) {
            (Some('"'), '\\') if !escaped => {
                escaped = true;
                continue;
            }
            (Some(q), c) if c == q && !escaped => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '#') => return &l[..i],
            _ => {}
        }
        escaped = false;
    }
    l
}

/// A list setting: a one-line array of strings (`["a", 'b\d']`, as the file and the Settings page
/// write it), or plain text split at `sep` (handy in an environment variable).
pub fn parse_list(v: &str, sep: char) -> Vec<String> {
    let v = v.trim();
    let Some(inner) = v.strip_prefix('[').and_then(|x| x.strip_suffix(']')) else {
        return v.split(sep).map(str::trim).filter(|x| !x.is_empty()).map(str::to_owned).collect();
    };
    let mut out = Vec::new();
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let mut s = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(x) => s.push(x),
                            None => {}
                        },
                        x => s.push(x),
                    }
                }
                out.push(s);
            }
            '\'' => out.push(chars.by_ref().take_while(|&c| c != '\'').collect()),
            c if c == ',' || c.is_whitespace() => {}
            c => {
                let mut s = String::from(c);
                while let Some(&x) = chars.peek().filter(|&&x| x != ',') {
                    s.push(x);
                    chars.next();
                }
                out.push(s.trim().to_owned());
            }
        }
    }
    out.retain(|x| !x.trim().is_empty());
    out
}

/// One string as the file writes it: a literal `'...'` unless it holds a quote.
fn toml_str(s: &str) -> String {
    if s.contains('\'') || s.contains('\n') {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
    } else {
        format!("'{s}'")
    }
}

fn toml_list(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|s| toml_str(s)).collect::<Vec<_>>().join(", "))
}

pub fn parse(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let l = strip_comment(l).trim();
            let (k, v) = l.split_once('=')?;
            let v = v.trim();
            let v = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(v);
            Some((k.trim().to_owned(), v.to_owned())).filter(|(k, _)| !k.is_empty() && !k.starts_with('['))
        })
        .collect()
}

/// The settings as the file says, ignoring the environment.
pub fn load_file() -> Settings {
    let mut s = Settings::default();
    if let Some(text) = path().and_then(|p| std::fs::read_to_string(p).ok()) {
        for (k, v) in parse(&text) {
            s.set(&k, &v);
        }
    }
    s
}

/// The settings in effect, and which keys an environment variable sets (and so locks).
pub fn load() -> (Settings, Vec<String>) {
    let file = path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default();
    let mut s = Settings::default();
    let mut from_env = Vec::new();
    for (key, env, _) in KEYS {
        let value = match std::env::var(env).ok().filter(|v| !v.is_empty()) {
            Some(v) => {
                from_env.push((*key).to_owned());
                v
            }
            None => match file.get(*key) {
                Some(v) => v.clone(),
                None => continue,
            },
        };
        s.set(key, &value);
    }
    (s, from_env)
}

fn truthy(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

impl Settings {
    /// Sets one key from text; unknown keys and unparsable values are ignored.
    pub fn set(&mut self, key: &str, v: &str) {
        match key {
            "keep_days" => self.keep_days = v.trim().parse().unwrap_or(self.keep_days),
            "max_events" => self.max_events = v.trim().parse().unwrap_or(self.max_events),
            "max_db_bytes" => self.max_db_bytes = parse_bytes(v).unwrap_or(self.max_db_bytes),
            "editor" => self.editor = v.trim().to_owned(),
            "agent_context" => self.agent_context = truthy(v).unwrap_or(self.agent_context),
            "stop_guard" => self.stop_guard = truthy(v).unwrap_or(self.stop_guard),
            "system_crashes" => self.system_crashes = truthy(v).unwrap_or(self.system_crashes),
            "redact" => self.redact = truthy(v).unwrap_or(self.redact),
            "redact_keys" => self.redact_keys = parse_list(v, ','),
            "redact_patterns" => self.redact_patterns = parse_list(v, '\n'),
            "redact_allow" => self.redact_allow = parse_list(v, ','),
            "addr" => self.addr = v.trim().to_owned(),
            "otlp_addr" => self.otlp_addr = v.trim().to_owned(),
            "remote_addr" => self.remote_addr = v.trim().to_owned(),
            "browser_origins" => self.browser_origins = parse_list(v, ','),
            "extension_origins" => self.extension_origins = parse_list(v, ','),
            "db" => self.db = v.trim().to_owned(),
            // An unknown layout keeps the current one, as a bad number keeps its value.
            "ui.layout" => {
                let v = v.trim().to_ascii_lowercase();
                if LAYOUTS.contains(&v.as_str()) {
                    self.ui_layout = v;
                }
            }
            _ => {}
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.keep_days > 3650 {
            return Err("keep_days: at most 3650".into());
        }
        if self.max_events != 0 && self.max_events < 1000 {
            return Err("max_events: at least 1000, or 0 for no cap".into());
        }
        if self.max_db_bytes != 0 && self.max_db_bytes < 10 * MB {
            return Err("max_db_bytes: at least 10 MB, or 0 for no cap".into());
        }
        for (k, a) in [("addr", &self.addr), ("otlp_addr", &self.otlp_addr), ("remote_addr", &self.remote_addr)] {
            if !(k != "addr" && a == "off") && a.parse::<std::net::SocketAddr>().is_err() {
                return Err(format!("{k}: expected host:port{}", if k == "addr" { "" } else { " or off" }));
            }
        }
        if let Some(e) = self.browser_origins.iter().find_map(|p| origin_pattern_error(p)) {
            return Err(e);
        }
        if let Some(bad) = self.extension_origins.iter().find(|o| !extension_origin_ok(o)) {
            return Err(format!("extension_origins: `{bad}`: expected an extension's origin such as {GLINT_EXTENSION_ORIGIN}"));
        }
        crate::Redactor::new(&self.redaction())?;
        Ok(())
    }

    /// The redaction rules these settings ask for.
    pub fn redaction(&self) -> crate::RedactConfig {
        crate::RedactConfig { enabled: self.redact, keys: self.redact_keys.clone(), patterns: self.redact_patterns.clone(), allow: self.redact_allow.clone() }
    }

    /// The file, with a comment on each key.
    pub fn to_file(&self) -> String {
        format!(
            "# Glint's settings. The Settings page in the Glint window edits this file; you can too.\n\
             # Each key can also be set by the environment variable named next to it, which wins.\n\
             \n\
             # Events older than this many days are deleted (0 keeps everything).          GLINT_KEEP_DAYS\n\
             keep_days = {}\n\
             # At most this many events are kept; the oldest go first (0: no cap).         GLINT_MAX_EVENTS\n\
             max_events = {}\n\
             # The database stays under this many bytes; the oldest events go first.     GLINT_MAX_DB_BYTES\n\
             # Units work too: \"500MB\", \"2GB\". 0: no cap.\n\
             max_db_bytes = {}\n\
             # Where files open: vscode, cursor, windsurf, zed, phpstorm, idea, webstorm, pycharm,\n\
             # sublime. Empty: the first one installed.                                    GLINT_EDITOR\n\
             editor = \"{}\"\n\
             # Coding agents hear about new failures with each prompt.                     GLINT_AGENT_CONTEXT\n\
             agent_context = {}\n\
             # An agent that wants to finish while programs failed is sent back once.      GLINT_STOP_GUARD\n\
             stop_guard = {}\n\
             # Also record crashes of system tools (Homebrew, /usr, interpreter installs). GLINT_SYSTEM_CRASHES\n\
             system_crashes = {}\n\
             \n\
             # Secrets (passwords, tokens, keys) are replaced before events are stored.    GLINT_REDACT\n\
             redact = {}\n\
             # More key names whose values are secret, e.g. [\"tax_id\"].                       GLINT_REDACT_KEYS\n\
             redact_keys = {}\n\
             # More regular expressions; a group named s marks the part to hide.          GLINT_REDACT_PATTERNS\n\
             redact_patterns = {}\n\
             # Keys never redacted, e.g. [\"csrf_token\"].                                  GLINT_REDACT_ALLOW\n\
             redact_allow = {}\n\
             \n\
             # Dev sites with their own names whose pages may send browser events, besides   GLINT_BROWSER_ORIGINS\n\
             # localhost, *.localhost and *.test, e.g. [\"*.ddev.site\", \"https://*.local.example.com\"].\n\
             browser_origins = {}\n\
             # Browser extensions that may send events for the pages they carry the script  GLINT_EXTENSION_ORIGINS\n\
             # to; the default is Glint's own Chrome extension. [] turns that off.\n\
             extension_origins = {}\n\
             \n\
             # These take effect when glintd restarts (glint install --only service).\n\
             addr = \"{}\"            # GLINT_ADDR\n\
             otlp_addr = \"{}\"        # GLINT_OTLP_ADDR  (\"off\" to disable)\n\
             # Linux hosts and other machines only: events in, nothing out. On Linux use the\n\
             # Docker bridge address (172.17.0.1:23600), not 0.0.0.0. Docker Desktop (Mac,\n\
             # Windows) needs nothing: containers reach host.docker.internal.  GLINT_REMOTE_ADDR\n\
             remote_addr = \"{}\"\n\
             db = \"{}\"         # GLINT_DB\n\
             \n\
             # The window's layout: answer (Answer first) or classic (tables per type).   GLINT_UI_LAYOUT\n\
             ui.layout = \"{}\"\n",
            self.keep_days, self.max_events, self.max_db_bytes, self.editor, self.agent_context, self.stop_guard, self.system_crashes, self.redact,
            toml_list(&self.redact_keys), toml_list(&self.redact_patterns), toml_list(&self.redact_allow), toml_list(&self.browser_origins), toml_list(&self.extension_origins), self.addr, self.otlp_addr, self.remote_addr, self.db, self.ui_layout
        )
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        self.validate()?;
        let p = path().ok_or("no home directory")?;
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let tmp = p.with_extension("toml.new");
        std::fs::write(&tmp, self.to_file()).and_then(|()| std::fs::rename(&tmp, &p)).map_err(|e| format!("writing {}: {e}", p.display()))?;
        Ok(p)
    }
}

/// `chrome-extension://<id>` (or another browser's `*-extension://`): a scheme ending in
/// `-extension` and an ID of letters, digits, `-` and `_`, with nothing after it.
pub fn extension_origin_ok(origin: &str) -> bool {
    let Some((scheme, id)) = origin.trim().split_once("://") else { return false };
    scheme.len() > "-extension".len()
        && scheme.ends_with("-extension")
        && scheme.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
        && !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Why a `browser_origins` entry is unusable (the matching itself is in glint-server's guard), if it is.
pub fn origin_pattern_error(pattern: &str) -> Option<String> {
    let p = pattern.trim().to_ascii_lowercase();
    let rest = p.strip_prefix("http://").or_else(|| p.strip_prefix("https://")).unwrap_or(&p);
    let name = rest.split(['/', ':']).next().unwrap_or("");
    let bare = name.strip_prefix("*.").unwrap_or(name);
    if bare.is_empty() || bare.contains('*') || rest.contains("://") {
        return Some(format!("browser_origins: `{pattern}`: expected a host such as site.local or *.ddev.site, with https:// if you like"));
    }
    if name.starts_with("*.") && !bare.contains('.') {
        return Some(format!("browser_origins: `{pattern}`: *. needs a name with a dot after it (*.ddev.site, not *.site)"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_round_trips() {
        let mut s = Settings {
            keep_days: 14,
            editor: "cursor".into(),
            stop_guard: false,
            remote_addr: "172.17.0.1:23600".into(),
            redact_keys: vec!["ssn".into(), "x-pin".into()],
            redact_patterns: vec![r"card (?P<s>\d{4})".into(), r#"it's "#.into(), r"a#b\\".into()],
            redact_allow: vec!["csrf_token".into()],
            browser_origins: vec!["*.ddev.site".into(), "https://*.local.example.com".into()],
            extension_origins: vec![GLINT_EXTENSION_ORIGIN.into(), "chrome-extension://abcdefghijklmnopabcdefghijklmnop".into()],
            ui_layout: "classic".into(),
            ..Settings::default()
        };
        s.validate().unwrap();
        let back = parse(&s.to_file());
        let mut t = Settings::default();
        for (k, v) in &back {
            t.set(k, v);
        }
        assert_eq!(s, t);
        s.max_events = 10;
        assert!(s.validate().is_err());
        s.max_events = 0;
        s.browser_origins = vec!["*.com".into()];
        assert!(s.validate().is_err());
        for bad in ["*", "https://", "a.*.b"] {
            assert!(origin_pattern_error(bad).is_some(), "{bad}");
        }
        s.browser_origins = Vec::new();
        s.extension_origins = vec!["https://evil.example".into()];
        assert!(s.validate().is_err());
        for bad in ["chrome-extension://", "chrome-extension://abc/x", "-extension://abc", "chrome://abc"] {
            assert!(!extension_origin_ok(bad), "{bad}");
        }
        assert!(extension_origin_ok(GLINT_EXTENSION_ORIGIN) && extension_origin_ok("moz-extension://0b1c-22_d"));
        s.extension_origins = Vec::new();
        s.redact_patterns = vec!["(".into()];
        assert!(s.validate().is_err());
    }

    #[test]
    fn database_size_cap() {
        assert_eq!(Settings::default().max_db_bytes, 500 * MB);
        let mut s = Settings::default();
        for (text, bytes) in [("2GB", 2048 * MB), ("300 MB", 300 * MB), ("300MiB", 300 * MB), ("20000000", 20_000_000), ("0", 0), ("800k", 800 * 1024)] {
            s.set("max_db_bytes", text);
            assert_eq!(s.max_db_bytes, bytes, "{text}");
        }
        s.set("max_db_bytes", "lots");
        assert_eq!(s.max_db_bytes, 800 * 1024, "unparsable text leaves it");
        assert!(s.validate().is_err(), "under 10 MB");
        s.max_db_bytes = 0;
        s.validate().unwrap();
        s.max_db_bytes = 123 * MB;
        assert_eq!(parse(&s.to_file()).get("max_db_bytes").map(String::as_str), Some("128974848"));
    }

    #[test]
    fn layout_is_answer_unless_set_to_a_known_one() {
        let mut s = Settings::default();
        assert_eq!(s.ui_layout, "answer");
        s.set("ui.layout", " Classic ");
        assert_eq!(s.ui_layout, "classic");
        s.set("ui.layout", "sideways");
        assert_eq!(s.ui_layout, "classic");
        assert_eq!(serde_json::to_value(&s).unwrap()["ui.layout"], "classic");
        let old: Settings = serde_json::from_value(serde_json::json!({
            "keep_days": 7, "max_events": 0, "max_db_bytes": 0, "editor": "", "agent_context": true, "stop_guard": true,
            "redact": true, "redact_keys": [], "redact_patterns": [], "redact_allow": [], "addr": "", "otlp_addr": "", "remote_addr": "", "db": ""
        }))
        .unwrap();
        assert_eq!(old.ui_layout, "answer");
    }

    #[test]
    fn lists() {
        assert_eq!(parse_list(r#"["a", 'b\d', "c\"q\\"]"#, ','), vec!["a", r"b\d", r#"c"q\"#]);
        assert_eq!(parse_list(" ssn, pin ,", ','), vec!["ssn", "pin"]);
        assert_eq!(parse_list("x\\d+\nACME-[0-9]+\n", '\n'), vec![r"x\d+", "ACME-[0-9]+"]);
        assert_eq!(parse_list("[]", ','), Vec::<String>::new());
        // As the Settings page sends it: JSON.
        let mut s = Settings::default();
        s.set("redact_patterns", &serde_json::json!([r"\bid-\d+"]).to_string());
        assert_eq!(s.redact_patterns, vec![r"\bid-\d+"]);
        assert_eq!(parse("p = ['a#b'] # c\n").get("p").map(String::as_str), Some("['a#b']"));
    }

    #[test]
    fn hand_written_lines() {
        let c = parse("# Glint\nkeep_days = 14\neditor = \"cursor\" # mine\naddr=127.0.0.1:23700\n[section]\n\nbad line\n");
        assert_eq!(c.get("keep_days").map(String::as_str), Some("14"));
        assert_eq!(c.get("editor").map(String::as_str), Some("cursor"));
        assert_eq!(c.len(), 3);
    }
}
