//! A regression test from what Glint recorded, as text to paste (`GET /v1/testgen`,
//! `glint_last_error action=test`, the window's "Copy as test"). Glint never writes it into the
//! project.
//!
//! - A request run: a test that sends the recorded request to the app and fails while it still
//!   answers 5xx (pytest + requests, jest or vitest + fetch, PHPUnit with Laravel's HTTP helpers
//!   or plain PHPUnit + curl).
//! - An exception whose frame recorded its values (`frames[].vars`): a unit test calling that
//!   function with those values (pytest, jest, vitest, PHPUnit).
//! - A failing test: the same, for the innermost function of the app's own code under the test
//!   that recorded values.
//!
//! Redacted values become placeholders read from the environment that stop the test with a clear
//! message while unset. Each test names the Glint run in a comment.

use std::path::{Path, PathBuf};

use glint_core::Hub;
use glint_protocol::Envelope;
use serde::Serialize;
use serde_json::Value;

use crate::replay::{self, Part, Parts, Recorded};

pub use glint_core::detect::RUNNERS;
const MARKER: &str = "[redacted]";

#[derive(Debug, Serialize)]
pub struct Generated {
    /// `request` or `function`.
    pub what: &'static str,
    pub runner: String,
    /// Runners this test can be written for (the window's override).
    pub runners: Vec<&'static str>,
    /// Why this runner, when the caller named none (`glint_core::detect`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decided: Option<glint_core::detect::Decided>,
    /// A file name that fits the runner's conventions, at the project root.
    pub filename: String,
    pub code: String,
    pub run: String,
    pub event: String,
}

/// What to write a test for.
#[derive(Debug, Default, serde::Deserialize)]
pub struct Ask {
    pub run: Option<String>,
    /// A failure event (an exception or failing test).
    pub id: Option<String>,
    pub project: Option<String>,
    pub runner: Option<String>,
    /// `request` or `function`; by default a run gives a request test and an event a unit test,
    /// each falling back to the other.
    pub what: Option<String>,
}

pub async fn generate(hub: &Hub, a: &Ask) -> Result<Generated, String> {
    let store = |e: glint_core::StoreError| format!("Glint store error: {e}");
    let failure = match a.id.as_deref().filter(|s| !s.is_empty()) {
        Some(id) => Some(hub.get(id.to_owned()).await.map_err(store)?.ok_or(format!("No event with id {id}"))?),
        None => None,
    };
    let run = a.run.clone().filter(|s| !s.is_empty()).or_else(|| failure.as_ref().map(|e| e.run.clone())).ok_or("pass run or id")?;
    let project = a.project.clone().or_else(|| failure.as_ref().map(|e| e.project.clone()));
    let failure = match failure {
        Some(e) => Some(e),
        None => {
            // The run's newest exception, for a unit test.
            let q = glint_core::Query { run: Some(run.clone()), project: project.clone(), kind: Some("core.exception".into()), limit: Some(20), ..Default::default() };
            hub.query(q).await.map_err(store)?.into_iter().rev().find(|e| target_frame(e).is_some())
        }
    };
    let request = replay::find(hub, &run, project.clone()).await;
    let want_function = match a.what.as_deref() {
        Some("function") => true,
        Some("request") => false,
        _ => a.id.is_some() || request.is_err(),
    };
    let runner = a.runner.as_deref().filter(|r| !r.is_empty() && *r != "auto");
    if let Some(r) = runner
        && !RUNNERS.contains(&r)
    {
        return Err(format!("unknown runner `{r}`: {}", RUNNERS.join(", ")));
    }
    // Without a runner, what the project chose, ran or names (glint_core::detect).
    let project = project.or_else(|| request.as_ref().ok().map(|r| r.project.clone()));
    let evidence = match &project {
        Some(p) => Evidence {
            choice: hub.project_prefs(p).await.ok().and_then(|x| x.runner),
            ev: glint_core::detect::RunnerEvidence::gather(hub, p).await,
            langs: glint_core::detect::event_langs(hub, Some(p)).await,
        },
        None => Evidence::default(),
    };
    let function = failure.as_ref().and_then(|e| target_frame(e).map(|f| (e, f)));
    match (want_function, function, request) {
        (true, Some((e, f)), _) | (false, Some((e, f)), Err(_)) => function_test(e, &f, runner, &evidence),
        (_, _, Ok(r)) => Ok(request_test(&r, runner, &evidence)),
        (_, None, Err(why)) => Err(match failure {
            Some(e) => format!("The failure {} recorded no values of the app's own code to call it with, and its run no request{}.", e.id, rerun_hint(&e)),
            None => why,
        }),
    }
}

/// What decides the runner when the caller names none.
#[derive(Default)]
struct Evidence {
    choice: Option<String>,
    ev: glint_core::detect::RunnerEvidence,
    langs: Vec<String>,
}

impl Evidence {
    fn candidates(&self, root: Option<&Path>) -> Vec<glint_core::detect::Decided> {
        glint_core::detect::runners(root, &self.ev, &self.langs, self.choice.as_deref())
    }
}

fn rerun_hint(e: &Envelope) -> String {
    let Some(t) = e.payload.get("test") else { return String::new() };
    let name = t.get("name").and_then(Value::as_str).unwrap_or("");
    let file = t.get("file").and_then(Value::as_str).unwrap_or("");
    match t.get("runner").and_then(Value::as_str).unwrap_or("") {
        "pytest" if name.contains("::") => format!("; rerun it alone: python -m pytest '{name}'"),
        "pytest" => format!("; rerun it alone: python -m pytest '{file}::{name}'"),
        r @ ("jest" | "vitest") => format!("; rerun it alone: npx {r} {file} -t '{name}'"),
        "phpunit" => format!("; rerun it alone: vendor/bin/phpunit --filter '{name}'"),
        _ => String::new(),
    }
}

// ------------------------------------------------------------------ project facts

/// The git checkout (or nearest folder with a project file) holding `file`.
fn project_root(file: &str) -> Option<PathBuf> {
    let mut dir = Path::new(file).parent();
    let mut fallback = None;
    while let Some(d) = dir {
        if d.join(".git").exists() {
            return Some(d.to_path_buf());
        }
        if fallback.is_none() && ["package.json", "pyproject.toml", "composer.json", "setup.py", "artisan"].iter().any(|f| d.join(f).exists()) {
            fallback = Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    // No project marker: the file's own folder, with the test next to it.
    fallback.or_else(|| Path::new(file).parent().map(Path::to_path_buf))
}

fn read_small(p: &Path) -> Option<String> {
    let meta = std::fs::metadata(p).ok()?;
    (meta.len() < 2 << 20).then(|| std::fs::read_to_string(p).ok()).flatten()
}

fn lang_of(e: &Envelope, file: Option<&str>) -> String {
    let by_file = file.and_then(|f| Path::new(f).extension()).and_then(|x| x.to_str()).map(|x| match x {
        "py" => "python",
        "php" => "php",
        "js" | "mjs" | "cjs" | "ts" | "mts" | "cts" | "jsx" | "tsx" => "js",
        _ => "",
    });
    match by_file.filter(|l| !l.is_empty()) {
        Some(l) => l.to_owned(),
        None => match e.origin.lang.as_deref().unwrap_or("") {
            "php" => "php".into(),
            "js" | "node" | "javascript" | "typescript" => "js".into(),
            _ => "python".into(),
        },
    }
}

fn rel(root: Option<&Path>, file: &str) -> String {
    root.and_then(|r| Path::new(file).strip_prefix(r).ok()).map_or_else(|| file.to_owned(), |p| p.to_string_lossy().into_owned())
}

fn ident(s: &str) -> String {
    let mut out: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    while out.contains("__") {
        out = out.replace("__", "_");
    }
    let out = out.trim_matches('_').to_owned();
    if out.is_empty() { "it".into() } else { out }
}

// ------------------------------------------------------------------ literals

#[derive(Clone, Copy, PartialEq)]
enum Lang {
    Py,
    Js,
    Php,
}

fn string_lit(s: &str, l: Lang) -> String {
    match l {
        Lang::Php => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'")),
        _ => serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into()),
    }
}

/// Parts as an expression: string literals joined with the placeholders' variables.
fn expr(parts: &Parts, l: Lang) -> String {
    let join = if l == Lang::Php { " . " } else { " + " };
    let items: Vec<String> = parts
        .iter()
        .filter(|p| !matches!(p, Part::Text(t) if t.is_empty()))
        .map(|p| match p {
            Part::Text(t) => string_lit(t, l),
            Part::Secret { secret } => var(secret, l),
        })
        .collect();
    if items.is_empty() { string_lit("", l) } else { items.join(join) }
}

fn var(name: &str, l: Lang) -> String {
    if l == Lang::Php { format!("${name}") } else { name.to_owned() }
}

/// The lines that read each placeholder from the environment and stop when it is unset.
fn secret_lines(names: &[String], l: Lang, indent: &str) -> String {
    if names.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    match l {
        Lang::Py => {
            out.push_str("# Glint redacted these values: set them in the environment to run the test.\n");
            for n in names {
                out.push_str(&format!("{n} = os.environ[\"{n}\"]\n"));
            }
        }
        Lang::Js => {
            out.push_str("// Glint redacted these values: set them in the environment to run the test.\n");
            out.push_str("const secret = (name) => process.env[name] ?? (() => { throw new Error(`${name} was redacted by Glint: set it to run this test`); })();\n");
            for n in names {
                out.push_str(&format!("const {n} = secret(\"{n}\");\n"));
            }
        }
        Lang::Php => {
            out.push_str(&format!("{indent}// Glint redacted these values: set them in the environment to run the test.\n"));
            for n in names {
                out.push_str(&format!("{indent}${n} = getenv('{n}') ?: throw new \\RuntimeException('{n} was redacted by Glint: set it to run this test');\n"));
            }
        }
    }
    out
}

/// A recorded value repr as code, or `None` when it is not a literal of `l` (an object, a cut
/// value): the test then says what was recorded and leaves the value to the reader.
fn literal(repr: &str, l: Lang) -> Option<String> {
    let mut r = repr.trim().to_owned();
    if r.contains('…') || r.starts_with('<') || r.contains(MARKER) {
        return None;
    }
    if l == Lang::Py {
        // Lists are recorded with their length: `[1, 2] (2)`.
        if r.starts_with('[')
            && let Some(i) = r.rfind("] (")
            && r.ends_with(')')
        {
            r.truncate(i + 1);
        }
    }
    let first = r.chars().next()?;
    let word = match l {
        Lang::Py => ["True", "False", "None"].contains(&r.as_str()),
        Lang::Js => ["true", "false", "null", "undefined", "NaN", "Infinity"].contains(&r.as_str()),
        Lang::Php => ["true", "false", "null"].contains(&r.as_str()),
    };
    let number = r.parse::<f64>().is_ok() || (l == Lang::Js && r.ends_with('n') && r[..r.len() - 1].parse::<i64>().is_ok());
    let quoted = (first == '"' || first == '\'') && r.len() >= 2 && r.ends_with(first);
    // Containers count when no object repr hides inside (`Name(`, `Name {`).
    let container = matches!(first, '[' | '{' | '(') && !has_object(&r);
    (word || number || quoted || container).then_some(r)
}

fn has_object(r: &str) -> bool {
    let b = r.as_bytes();
    b.windows(2).any(|w| (w[0].is_ascii_alphanumeric() || w[0] == b'_') && (w[1] == b'(' || w[1] == b'{'))
        || r.contains(" {")
            && r.split(" {").next().is_some_and(|s| s.chars().last().is_some_and(char::is_alphanumeric))
}

// ------------------------------------------------------------------ request tests

/// The status assertion: a 5xx must stop happening; another status stays as recorded.
fn status_check(r: &Recorded) -> (bool, u64) {
    match r.status {
        Some(s) if s >= 500 => (true, s),
        Some(s) => (false, s),
        None => (true, 500),
    }
}

fn base_url(r: &Recorded) -> String {
    let url = replay::plain(&r.url, MARKER);
    let after = url.find("://").map_or(0, |i| i + 3);
    let end = url[after..].find('/').map_or(url.len(), |j| after + j);
    url[..end].to_owned()
}

/// The path and query, with placeholders.
fn path_parts(r: &Recorded) -> Parts {
    let base = base_url(r);
    let mut out = Vec::new();
    let mut skip = base.len();
    for p in &r.url {
        match p {
            Part::Text(t) if skip > 0 => {
                let n = skip.min(t.len());
                skip -= n;
                if n < t.len() {
                    out.push(Part::Text(t[n..].to_owned()));
                }
            }
            other => out.push(other.clone()),
        }
    }
    if out.is_empty() {
        out.push(Part::Text("/".into()));
    }
    out
}

fn secret_names(r: &Recorded) -> Vec<String> {
    r.secrets.iter().map(|(n, _)| n.clone()).collect()
}

fn header_list(r: &Recorded) -> Vec<(String, Parts)> {
    r.kept_headers().cloned().collect()
}

fn request_test(r: &Recorded, runner: Option<&str>, evidence: &Evidence) -> Generated {
    let root = r.file.as_deref().and_then(project_root);
    // A request test can use any runner: the project's choice wins, else the runner of the
    // server's language.
    let decided = match runner {
        Some(_) => None,
        None => {
            let c = evidence.candidates(root.as_deref());
            Some(if c[0].source == glint_core::detect::Source::Choice { c[0].clone() } else { glint_core::detect::runner_for(&c, r.lang.as_deref(), root.as_deref()) })
        }
    };
    let runner = runner.map(str::to_owned).or_else(|| decided.as_ref().map(|d| d.value.clone())).unwrap_or_else(|| "pytest".into());
    let name = ident(&format!("{} {}", r.method, r.route.as_deref().unwrap_or(&r.path())));
    let (code, filename) = match runner.as_str() {
        "jest" | "vitest" | "node" | "mocha" => (request_js(r, &runner, &name), js_filename(&name, &runner, runner != "jest")),
        "laravel" => (request_laravel(r, &name), format!("tests/Feature/{}RegressionTest.php", pascal(&name))),
        "phpunit" => (request_phpunit(r, &name), format!("tests/{}RegressionTest.php", pascal(&name))),
        _ => (request_py(r, &name), format!("test_{name}_regression.py")),
    };
    Generated { what: "request", runner, runners: RUNNERS.to_vec(), decided, filename, code, run: r.run.clone(), event: r.event.clone() }
}

fn comment_head(r: &Recorded, c: &str) -> String {
    let mut s = format!("{c} Regression test from Glint run {}: {} {}", r.run, r.method, r.path());
    if let Some(st) = r.status {
        s.push_str(&format!(" answered {st}"));
    }
    s.push('\n');
    if let Some(n) = &r.body_note {
        s.push_str(&format!("{c} The recorded body is not complete ({n}): fill in the rest.\n"));
    }
    s
}

fn request_py(r: &Recorded, name: &str) -> String {
    let l = Lang::Py;
    let mut s = comment_head(r, "#");
    s.push_str("import os\n\nimport requests\n\n");
    s.push_str(&format!("BASE_URL = os.environ.get(\"APP_URL\", {})\n", string_lit(&base_url(r), l)));
    s.push_str(&secret_lines(&secret_names(r), l, ""));
    s.push_str(&format!("\n\ndef test_{name}():\n"));
    s.push_str(&format!("    response = requests.request(\n        {},\n        BASE_URL + {},\n", string_lit(&r.method, l), expr(&path_parts(r), l)));
    let headers = header_list(r);
    if !headers.is_empty() {
        s.push_str("        headers={\n");
        for (k, v) in &headers {
            s.push_str(&format!("            {}: {},\n", string_lit(k, l), expr(v, l)));
        }
        s.push_str("        },\n");
    }
    if let Some(b) = &r.body {
        if r.body_base64 {
            s.push_str(&format!("        data=__import__(\"base64\").b64decode({}),\n", string_lit(&replay::plain(b, ""), l)));
        } else {
            s.push_str(&format!("        data={},\n", expr(b, l)));
        }
    }
    s.push_str("        allow_redirects=False,\n        timeout=10,\n    )\n");
    let (fixed, st) = status_check(r);
    if fixed {
        s.push_str(&format!("    assert response.status_code < 500, response.text  # Glint recorded {st}\n"));
    } else {
        s.push_str(&format!("    assert response.status_code == {st}, response.text\n"));
    }
    s
}

/// Where a JS test goes and its extension: Mocha reads `test/`; ESM gets `.mjs`.
fn js_filename(name: &str, runner: &str, esm: bool) -> String {
    let ext = if esm { "mjs" } else { "js" };
    match runner {
        "mocha" => format!("test/{name}.regression.test.{ext}"),
        _ => format!("{name}.regression.test.{ext}"),
    }
}

/// The lines that bring in a JS runner's test function and assertions.
fn js_imports(runner: &str, esm: bool) -> &'static str {
    match (runner, esm) {
        ("vitest", _) => "import { expect, test } from \"vitest\";\n",
        ("node", true) => "import test from \"node:test\";\nimport assert from \"node:assert/strict\";\n",
        ("node", false) => "const test = require(\"node:test\");\nconst assert = require(\"node:assert/strict\");\n",
        ("mocha", true) => "import assert from \"node:assert/strict\";\n",
        ("mocha", false) => "const assert = require(\"node:assert/strict\");\n",
        _ => "",
    }
}

fn request_js(r: &Recorded, runner: &str, name: &str) -> String {
    let l = Lang::Js;
    let mut s = comment_head(r, "//");
    let imports = js_imports(runner, true);
    if !imports.is_empty() {
        s.push_str(imports);
        s.push('\n');
    }
    let plain = matches!(runner, "node" | "mocha");
    let test_fn = if runner == "mocha" { "it" } else { "test" };
    s.push_str(&format!("const BASE_URL = process.env.APP_URL ?? {};\n", string_lit(&base_url(r), l)));
    s.push_str(&secret_lines(&secret_names(r), l, ""));
    s.push_str(&format!("\n{test_fn}({}, async () => {{\n", string_lit(&format!("{} {} does not fail", r.method, r.route.as_deref().unwrap_or(&r.path())), l)));
    let _ = name;
    s.push_str(&format!("  const response = await fetch(BASE_URL + {}, {{\n    method: {},\n", expr(&path_parts(r), l), string_lit(&r.method, l)));
    let headers = header_list(r);
    if !headers.is_empty() {
        s.push_str("    headers: {\n");
        for (k, v) in &headers {
            s.push_str(&format!("      {}: {},\n", string_lit(k, l), expr(v, l)));
        }
        s.push_str("    },\n");
    }
    if let Some(b) = &r.body {
        if r.body_base64 {
            s.push_str(&format!("    body: Buffer.from({}, \"base64\"),\n", string_lit(&replay::plain(b, ""), l)));
        } else {
            s.push_str(&format!("    body: {},\n", expr(b, l)));
        }
    }
    s.push_str("    redirect: \"manual\",\n  });\n");
    let (fixed, st) = status_check(r);
    match (fixed, plain) {
        (true, false) => s.push_str(&format!("  expect(response.status).toBeLessThan(500); // Glint recorded {st}\n")),
        (false, false) => s.push_str(&format!("  expect(response.status).toBe({st});\n")),
        (true, true) => s.push_str(&format!("  assert.ok(response.status < 500, \"Glint recorded {st}\");\n")),
        (false, true) => s.push_str(&format!("  assert.equal(response.status, {st});\n")),
    }
    s.push_str("});\n");
    s
}

fn pascal(name: &str) -> String {
    name.split('_').filter(|w| !w.is_empty()).map(|w| {
        let mut c = w.chars();
        c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
    }).collect()
}

fn request_laravel(r: &Recorded, name: &str) -> String {
    let l = Lang::Php;
    let mut s = String::from("<?php\n\n");
    s.push_str(&comment_head(r, "//"));
    s.push_str("\nnamespace Tests\\Feature;\n\nuse Tests\\TestCase;\n\n");
    s.push_str(&format!("class {}RegressionTest extends TestCase\n{{\n", pascal(name)));
    s.push_str(&format!("    public function test_{name}(): void\n    {{\n"));
    s.push_str(&secret_lines(&secret_names(r), l, "        "));
    let headers: Vec<(String, Parts)> = header_list(r).into_iter().filter(|(k, _)| !k.eq_ignore_ascii_case("content-type")).collect();
    let content_type = r.header("content-type").map(|v| replay::plain(v, "")).unwrap_or_default();
    let mut call = String::from("        $response = $this");
    if !headers.is_empty() {
        call.push_str("->withHeaders([\n");
        for (k, v) in &headers {
            call.push_str(&format!("            {} => {},\n", string_lit(k, l), expr(v, l)));
        }
        call.push_str("        ])");
    }
    let uri = expr(&path_parts(r), l);
    let method = r.method.to_ascii_lowercase();
    match &r.body {
        Some(b) if !r.body_base64 => {
            let server = format!("['CONTENT_TYPE' => {}]", string_lit(if content_type.is_empty() { "application/x-www-form-urlencoded" } else { &content_type }, l));
            call.push_str(&format!("->call({}, {uri}, [], [], [], {server}, {})", string_lit(&r.method, l), expr(b, l)));
        }
        _ if ["get", "post", "put", "patch", "delete", "options"].contains(&method.as_str()) => call.push_str(&format!("->{method}({uri})")),
        _ => call.push_str(&format!("->call({}, {uri})", string_lit(&r.method, l))),
    }
    s.push_str(&call);
    s.push_str(";\n\n");
    let (fixed, st) = status_check(r);
    if fixed {
        s.push_str(&format!("        $this->assertLessThan(500, $response->status(), $response->content()); // Glint recorded {st}\n"));
    } else {
        s.push_str(&format!("        $response->assertStatus({st});\n"));
    }
    s.push_str("    }\n}\n");
    s
}

fn request_phpunit(r: &Recorded, name: &str) -> String {
    let l = Lang::Php;
    let mut s = String::from("<?php\n\n");
    s.push_str(&comment_head(r, "//"));
    s.push_str("\nuse PHPUnit\\Framework\\TestCase;\n\n");
    s.push_str(&format!("final class {}RegressionTest extends TestCase\n{{\n", pascal(name)));
    s.push_str(&format!("    public function test_{name}(): void\n    {{\n"));
    s.push_str(&secret_lines(&secret_names(r), l, "        "));
    s.push_str(&format!("        $base = getenv('APP_URL') ?: {};\n", string_lit(&base_url(r), l)));
    s.push_str(&format!("        $curl = curl_init($base . {});\n", expr(&path_parts(r), l)));
    s.push_str(&format!("        curl_setopt($curl, CURLOPT_CUSTOMREQUEST, {});\n", string_lit(&r.method, l)));
    let headers = header_list(r);
    if !headers.is_empty() {
        s.push_str("        curl_setopt($curl, CURLOPT_HTTPHEADER, [\n");
        for (k, v) in &headers {
            let mut parts = vec![Part::Text(format!("{k}: "))];
            parts.extend(v.iter().cloned());
            s.push_str(&format!("            {},\n", expr(&parts, l)));
        }
        s.push_str("        ]);\n");
    }
    if let Some(b) = &r.body {
        let body = if r.body_base64 { format!("base64_decode({})", string_lit(&replay::plain(b, ""), l)) } else { expr(b, l) };
        s.push_str(&format!("        curl_setopt($curl, CURLOPT_POSTFIELDS, {body});\n"));
    }
    s.push_str("        curl_setopt($curl, CURLOPT_RETURNTRANSFER, true);\n        $body = (string) curl_exec($curl);\n        $status = curl_getinfo($curl, CURLINFO_RESPONSE_CODE);\n\n");
    let (fixed, st) = status_check(r);
    if fixed {
        s.push_str(&format!("        $this->assertLessThan(500, $status, $body); // Glint recorded {st}\n"));
    } else {
        s.push_str(&format!("        $this->assertSame({st}, $status, $body);\n"));
    }
    s.push_str("    }\n}\n");
    s
}

// ------------------------------------------------------------------ function tests

/// The frame a unit test calls: the innermost frame of the app's own code (not vendor, not a
/// test file) that recorded values.
#[derive(Debug, Clone)]
struct Target {
    file: String,
    line: u64,
    func: String,
    class: Option<String>,
    vars: Vec<(String, String)>,
}

fn is_test_file(f: &str) -> bool {
    let base = f.rsplit(['/', '\\']).next().unwrap_or(f);
    base.starts_with("test_") || base.ends_with("_test.py") || base.contains(".test.") || base.contains(".spec.") || base.ends_with("Test.php") || f.contains("/tests/") || f.contains("/__tests__/")
}

/// Library code an SDK did not mark `vendor` (a Homebrew Python's standard library, say).
fn looks_vendor(f: &str) -> bool {
    ["/site-packages/", "/dist-packages/", "/node_modules/", "/vendor/", "/lib/python", "Python.framework/", "/Cellar/", "/usr/lib/", "/usr/local/lib/"].iter().any(|v| f.contains(v))
        || f.starts_with("node:")
        || !f.starts_with('/') && !f.contains(":\\")
}

fn target_frame(e: &Envelope) -> Option<Target> {
    if e.kind != "core.exception" {
        return None;
    }
    let frames = e.payload.get("frames")?.as_array()?;
    frames.iter().find_map(|f| {
        if f.get("vendor").and_then(Value::as_bool) == Some(true) {
            return None;
        }
        let file = f.get("file").and_then(Value::as_str)?;
        let vars = f.get("vars").and_then(Value::as_object).filter(|v| !v.is_empty())?;
        let func = f.get("fn").and_then(Value::as_str)?;
        if is_test_file(file) || looks_vendor(file) || func.starts_with('<') || func == "{main}" || func.contains("{closure") || func == "<module>" {
            return None;
        }
        Some(Target {
            file: file.to_owned(),
            line: f.get("line").and_then(Value::as_u64).unwrap_or(0),
            func: func.rsplit(['.', ':']).next().unwrap_or(func).to_owned(),
            class: f.get("class").and_then(Value::as_str).map(str::to_owned).or_else(|| func.contains('.').then(|| func.rsplit_once('.').map(|(c, _)| c.to_owned())).flatten()),
            vars: vars.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.trim_start_matches('$').to_owned(), v.to_owned()))).collect(),
        })
    })
}

/// The parameter names of `func` defined above `line` in `source`, in order.
fn params(source: &str, func: &str, line: u64, l: Lang) -> Option<Vec<String>> {
    let lines: Vec<&str> = source.lines().collect();
    let upto = usize::try_from(line).unwrap_or(0).min(lines.len());
    let head = |t: &str| -> bool {
        let t = t.trim_start();
        match l {
            Lang::Py => t.strip_prefix("async ").unwrap_or(t).strip_prefix("def ").is_some_and(|r| r.starts_with(func) && r[func.len()..].trim_start().starts_with('(')),
            Lang::Php => t.contains(&format!("function {func}(")) || t.contains(&format!("function {func} (")),
            Lang::Js => {
                t.contains(&format!("function {func}("))
                    || t.contains(&format!("function {func} ("))
                    || t.contains(&format!("{func} = ("))
                    || t.contains(&format!("{func} = async ("))
                    || t.contains(&format!("{func}: ("))
                    || t.strip_prefix("async ").unwrap_or(t).strip_prefix("static ").unwrap_or(t).starts_with(&format!("{func}("))
            }
        }
    };
    let start = (0..upto).rev().find(|&i| head(lines[i]))?;
    let text: String = lines[start..lines.len().min(start + 30)].join("\n");
    let open = text.find(func).map(|i| i + func.len()).and_then(|i| text[i..].find('(').map(|j| i + j))?;
    let mut depth = 0;
    let mut end = None;
    for (i, c) in text[open..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(open + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let inner = &text[open + 1..end?];
    let mut out = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    for c in inner.chars().chain(std::iter::once(',')) {
        match c {
            '(' | '[' | '{' | '<' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' | '}' | '>' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => {
                let p = cur.trim().to_owned();
                cur.clear();
                if p.is_empty() {
                    continue;
                }
                let name = p.split(['=', ':']).next().unwrap_or("").trim();
                let name = name.rsplit(' ').next().unwrap_or(name).trim_start_matches(['$', '&']).trim_start_matches("...").to_owned();
                if name.starts_with('*') || name == "/" {
                    continue; // Python's separators, *args and **kwargs: keyword calls skip them
                }
                if name.is_empty() || p.starts_with('{') || p.starts_with('[') {
                    out.push(String::new()); // a parameter Glint cannot name
                    continue;
                }
                out.push(name);
            }
            _ => cur.push(c),
        }
    }
    if l == Lang::Py && matches!(out.first().map(String::as_str), Some("self" | "cls")) {
        out.remove(0);
    }
    Some(out)
}

fn function_test(e: &Envelope, t: &Target, runner: Option<&str>, evidence: &Evidence) -> Result<Generated, String> {
    let lang = lang_of(e, Some(&t.file));
    let root = project_root(&t.file);
    let runners: Vec<&'static str> = match lang.as_str() {
        "php" => vec!["phpunit", "laravel"],
        "js" => vec!["jest", "vitest", "node", "mocha"],
        _ => vec!["pytest"],
    };
    // A unit test is written in the failing code's language: the first runner of that language.
    let decided = runner.is_none().then(|| glint_core::detect::runner_for(&evidence.candidates(root.as_deref()), Some(&lang), root.as_deref()));
    let runner: &str = match runner {
        Some(r) if runners.contains(&r) => r,
        Some(r) => return Err(format!("a unit test of {} code is written for {}, not {r}; a request test can use any runner", lang, runners.join(" or "))),
        None => runners.iter().copied().find(|r| decided.as_ref().is_some_and(|d| d.value == *r)).unwrap_or(runners[0]),
    };
    let l = match lang.as_str() {
        "php" => Lang::Php,
        "js" => Lang::Js,
        _ => Lang::Py,
    };
    let source = read_small(Path::new(&t.file)).unwrap_or_default();
    // PHP records arguments by parameter name; Python and Node record locals too, so the
    // function's own parameters come from its source.
    let names: Vec<String> = if l == Lang::Php { t.vars.iter().map(|(k, _)| k.clone()).collect() } else { params(&source, &t.func, t.line, l).unwrap_or_default() };
    let mut args: Vec<(String, Option<String>, String)> = Vec::new(); // name, literal, recorded
    let mut secrets = Vec::new();
    for n in &names {
        let recorded = t.vars.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
        match recorded {
            Some(v) if v.contains(MARKER) => {
                let name = n.to_ascii_uppercase();
                secrets.push(name.clone());
                args.push((n.clone(), Some(var(&name, l)), v));
            }
            Some(v) => args.push((n.clone(), literal(&v, l), v)),
            None => args.push((n.clone(), None, "not recorded".into())),
        }
    }
    let class = &e.payload.get("class").and_then(Value::as_str).unwrap_or("Exception").to_owned();
    let message = e.payload.get("message").and_then(Value::as_str).unwrap_or("");
    let message: String = message.chars().take(120).collect();
    let file = rel(root.as_deref(), &t.file);
    let test = e.payload.get("test").and_then(|t| t.get("name")).and_then(Value::as_str);
    let name = ident(&t.func);
    let mut head = vec![
        format!("Regression test from Glint run {} (event {}):", e.run, e.id),
        format!("{}({}) raised {class}: {message}", t.func, args.iter().map(|(n, _, _)| n.as_str()).collect::<Vec<_>>().join(", ")),
    ];
    if let Some(tn) = test {
        head.push(format!("while the test {tn} ran"));
    }
    if names.is_empty() && !t.vars.is_empty() {
        head.push(format!("Glint recorded {} but could not read the parameters of {}; pass what it needs.", t.vars.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", "), t.func));
    }
    let (code, filename) = match l {
        Lang::Py => (function_py(t, &file, &head, &args, &secrets, &name), format!("test_{name}_regression.py")),
        Lang::Js => (function_js(t, &file, &head, &args, &secrets, runner, root.as_deref()), js_filename(&name, runner, runner == "vitest" || is_esm(root.as_deref(), &t.file))),
        Lang::Php => (function_php(t, &file, &head, &args, &secrets, &name, runner), format!("tests/{}RegressionTest.php", pascal(&name))),
    };
    Ok(Generated { what: "function", runner: runner.to_owned(), runners, decided, filename, code, run: e.run.clone(), event: e.id.clone() })
}

fn arg_lines(args: &[(String, Option<String>, String)], l: Lang, indent: &str) -> Vec<String> {
    args.iter()
        .map(|(n, lit, rec)| match (lit, l) {
            (Some(v), Lang::Py) => format!("{indent}{n}={v},"),
            (Some(v), _) => format!("{indent}{v}, // {n}"),
            (None, Lang::Py) => format!("{indent}{n}=...,  # Glint recorded {rec}: build this value"),
            (None, Lang::Js) => format!("{indent}undefined, // {n}: Glint recorded {rec}; build this value"),
            (None, Lang::Php) => format!("{indent}null, // ${n}: Glint recorded {rec}; build this value"),
        })
        .collect()
}

fn function_py(t: &Target, file: &str, head: &[String], args: &[(String, Option<String>, String)], secrets: &[String], name: &str) -> String {
    let module = file.trim_end_matches(".py").trim_start_matches("src/").replace(['/', '\\'], ".");
    let mut s: String = head.iter().map(|h| format!("# {h}\n")).collect();
    s.push_str("# Run from the project root: python -m pytest <this file>\n");
    if !secrets.is_empty() {
        s.push_str("import os\n\n");
    }
    let call = match &t.class {
        Some(c) => {
            s.push_str(&format!("from {module} import {c}\n"));
            format!("{c}(...).{}", t.func) // the instance needs building
        }
        None => {
            s.push_str(&format!("from {module} import {}\n", t.func));
            t.func.clone()
        }
    };
    if !secrets.is_empty() {
        s.push('\n');
        s.push_str(&secret_lines(secrets, Lang::Py, ""));
    }
    s.push_str(&format!("\n\ndef test_{name}_does_not_raise():\n"));
    if t.class.is_some() {
        s.push_str(&format!("    # Glint recorded no constructor arguments for {}: build the instance.\n", t.class.as_deref().unwrap_or("")));
    }
    if args.is_empty() {
        s.push_str(&format!("    {call}()\n"));
    } else {
        s.push_str(&format!("    {call}(\n{}\n    )\n", arg_lines(args, Lang::Py, "        ").join("\n")));
    }
    s
}

fn is_esm(root: Option<&Path>, file: &str) -> bool {
    file.ends_with(".mjs") || (!file.ends_with(".cjs") && root.and_then(|r| read_small(&r.join("package.json"))).is_some_and(|p| p.contains("\"type\": \"module\"") || p.contains("\"type\":\"module\"")))
}

fn function_js(t: &Target, file: &str, head: &[String], args: &[(String, Option<String>, String)], secrets: &[String], runner: &str, root: Option<&Path>) -> String {
    let mut s: String = head.iter().map(|h| format!("// {h}\n")).collect();
    // Mocha's tests live in test/, one folder down from the project root.
    let path = if runner == "mocha" { format!("../{file}") } else { format!("./{file}") };
    let esm = runner == "vitest" || is_esm(root, &t.file);
    let what = t.class.clone().unwrap_or_else(|| t.func.clone());
    s.push_str(js_imports(runner, esm));
    if esm {
        s.push_str(&format!("import {{ {what} }} from {};\n", string_lit(&path, Lang::Js)));
    } else {
        s.push_str(&format!("const {{ {what} }} = require({});\n", string_lit(&path, Lang::Js)));
    }
    if !secrets.is_empty() {
        s.push('\n');
        s.push_str(&secret_lines(secrets, Lang::Js, ""));
    }
    let call = match &t.class {
        Some(c) => format!("new {c}(/* Glint recorded no constructor arguments: build the instance */).{}", t.func),
        None => t.func.clone(),
    };
    let test_fn = if runner == "mocha" { "it" } else { "test" };
    s.push_str(&format!("\n{test_fn}({}, () => {{\n", string_lit(&format!("{} does not throw", t.func), Lang::Js)));
    let body = if args.is_empty() { format!("{call}()") } else { format!("{call}(\n{}\n    )", arg_lines(args, Lang::Js, "      ").join("\n")) };
    if matches!(runner, "node" | "mocha") {
        s.push_str(&format!("  assert.doesNotThrow(() =>\n    {body},\n  );\n}});\n"));
    } else {
        s.push_str(&format!("  expect(() =>\n    {body},\n  ).not.toThrow();\n}});\n"));
    }
    s
}

fn function_php(t: &Target, file: &str, head: &[String], args: &[(String, Option<String>, String)], secrets: &[String], name: &str, runner: &str) -> String {
    let mut s = String::from("<?php\n\n");
    s.extend(head.iter().map(|h| format!("// {h}\n")));
    let laravel = runner == "laravel";
    if laravel {
        s.push_str("\nnamespace Tests\\Unit;\n\nuse Tests\\TestCase;\n");
    } else {
        s.push_str("\nuse PHPUnit\\Framework\\TestCase;\n");
    }
    s.push_str(&format!("\nfinal class {}RegressionTest extends TestCase\n{{\n", pascal(name)));
    s.push_str(&format!("    public function test_{name}_does_not_throw(): void\n    {{\n"));
    if !laravel && t.class.is_none() {
        s.push_str(&format!("        require_once dirname(__DIR__) . {};\n", string_lit(&format!("/{file}"), Lang::Php)));
    }
    s.push_str(&secret_lines(secrets, Lang::Php, "        "));
    let call = match &t.class {
        Some(c) if laravel => format!("app(\\{}::class)->{}", c.trim_start_matches('\\'), t.func),
        Some(c) => format!("(new \\{}(/* Glint recorded no constructor arguments */))->{}", c.trim_start_matches('\\'), t.func),
        None => t.func.clone(),
    };
    if args.is_empty() {
        s.push_str(&format!("        {call}();\n"));
    } else {
        s.push_str(&format!("        {call}(\n{}\n        );\n", arg_lines(args, Lang::Php, "            ").join("\n")));
    }
    s.push_str("        $this->addToAssertionCount(1); // reached: it did not throw\n    }\n}\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn env(payload: Value, lang: &str) -> Envelope {
        serde_json::from_value(json!({
            "v": 1, "id": "01EV", "ts": "2026-11-29T10:00:00Z", "run": "python-01RUN", "project": "shop", "kind": "core.exception",
            "origin": {"lang": lang}, "payload": payload
        }))
        .unwrap()
    }

    #[test]
    fn literals_per_language() {
        assert_eq!(literal("[1, 2] (2)", Lang::Py).as_deref(), Some("[1, 2]"));
        assert_eq!(literal("'gbp'", Lang::Py).as_deref(), Some("'gbp'"));
        assert_eq!(literal("{'a': 1}", Lang::Py).as_deref(), Some("{'a': 1}"));
        assert!(literal("Txn(ref='C1')", Lang::Py).is_none());
        assert!(literal("<Session>", Lang::Py).is_none());
        assert!(literal("'abc…", Lang::Py).is_none());
        assert!(literal("[redacted]", Lang::Py).is_none());
        assert_eq!(literal("{items: 2}", Lang::Js).as_deref(), Some("{items: 2}"));
        assert!(literal("Cart {items: 2}", Lang::Js).is_none());
        assert_eq!(literal("['a' => 1]", Lang::Php).as_deref(), Some("['a' => 1]"));
        assert!(literal("Order(id=7)", Lang::Php).is_none());
    }

    #[test]
    fn parameters_from_source() {
        let py = "import x\n\nclass A:\n    def total(self, items: list[int], rate=0.2, *, round_to: int = 2):\n        a = 1\n        return 1 / 0\n";
        assert_eq!(params(py, "total", 6, Lang::Py).unwrap(), ["items", "rate", "round_to"]);
        let js = "export function cartTotal(items, { tax } = {}, ...rest) {\n  return items.x.y;\n}\n";
        assert_eq!(params(js, "cartTotal", 2, Lang::Js).unwrap(), ["items", "", "rest"]);
        let arrow = "const add = (a, b = 2) => {\n  throw new Error('x');\n};\n";
        assert_eq!(params(arrow, "add", 2, Lang::Js).unwrap(), ["a", "b"]);
        let php = "function charge(?Card $card, int $amount = 0) {\n  throw new Exception();\n}\n";
        assert_eq!(params(php, "charge", 2, Lang::Php).unwrap(), ["card", "amount"]);
    }

    #[test]
    fn a_unit_test_calls_the_failing_function_with_its_values() {
        let e = env(
            json!({"class": "KeyError", "message": "'gbp'", "frames": [
                {"file": "/nonexistent/site-packages/x.py", "line": 1, "vendor": true},
                {"file": "/nonexistent/app/fx.py", "line": 6, "fn": "to_base", "vars": {"amount": "1250", "currency": "'gbp'", "token": "[redacted]", "rates": "<Rates>"}}
            ]}),
            "python",
        );
        let t = target_frame(&e).unwrap();
        let args = vec![
            ("amount".to_owned(), literal("1250", Lang::Py), "1250".to_owned()),
            ("currency".to_owned(), literal("'gbp'", Lang::Py), "'gbp'".to_owned()),
            ("token".to_owned(), Some("TOKEN".to_owned()), "[redacted]".to_owned()),
            ("rates".to_owned(), literal("<Rates>", Lang::Py), "<Rates>".to_owned()),
        ];
        let code = function_py(&t, "app/fx.py", &["Regression test from Glint run python-01RUN (event 01EV):".into()], &args, &["TOKEN".into()], "to_base");
        assert!(code.contains("from app.fx import to_base"), "{code}");
        assert!(code.contains("amount=1250,") && code.contains("currency='gbp',") && code.contains("token=TOKEN,"), "{code}");
        assert!(code.contains("TOKEN = os.environ[\"TOKEN\"]"), "{code}");
        assert!(code.contains("rates=...,  # Glint recorded <Rates>"), "{code}");
        assert!(code.contains("python-01RUN"), "{code}");
        assert!(!code.contains(MARKER), "{code}");
    }

    #[test]
    fn a_request_test_never_carries_a_redacted_value() {
        let e: Envelope = serde_json::from_value(json!({
            "v": 1, "id": "01R", "ts": "2026-11-29T10:00:00Z", "run": "js-01RUN", "project": "shop", "kind": "core.measure", "origin": {"lang": "js"},
            "payload": {"name": "POST /login → 500", "method": "POST", "url": "http://127.0.0.1:3000/login?next=%2F", "route": "/login", "status": 500,
                "request": {"headers": {"Authorization": "Bearer [redacted]", "Content-Type": "application/json", "User-Agent": "curl/8"}, "body": "{\"user\":\"ann\",\"password\":\"[redacted]\"}"}}
        }))
        .unwrap();
        let r = replay::from_event(&e).unwrap();
        for runner in ["pytest", "jest", "vitest", "node", "mocha", "laravel", "phpunit"] {
            let g = request_test(&r, Some(runner), &Evidence::default());
            assert!(!g.code.contains(MARKER), "{runner}: {}", g.code);
            assert!(g.code.contains("js-01RUN"), "{runner}");
            assert!(g.code.contains("PASSWORD") && g.code.contains("AUTHORIZATION"), "{runner}: {}", g.code);
            assert!(!g.code.contains("User-Agent"), "{runner}");
        }
        let py = request_test(&r, Some("pytest"), &Evidence::default()).code;
        assert!(py.contains("\"Authorization\": \"Bearer \" + AUTHORIZATION,"), "{py}");
        assert!(py.contains("BASE_URL + \"/login?next=%2F\""), "{py}");
        assert!(py.contains("assert response.status_code < 500"), "{py}");
        let node = request_test(&r, Some("node"), &Evidence::default());
        assert!(node.code.contains("import test from \"node:test\";") && node.code.contains("assert.ok(response.status < 500"), "{}", node.code);
        assert_eq!(node.filename, "post_login.regression.test.mjs");
        let mocha = request_test(&r, Some("mocha"), &Evidence::default());
        assert!(mocha.code.contains("\nit(\"POST /login does not fail\"") && !mocha.code.contains("expect("), "{}", mocha.code);
        assert!(mocha.filename.starts_with("test/"));
    }

    #[test]
    fn without_a_runner_the_project_decides() {
        let e: Envelope = serde_json::from_value(json!({
            "v": 1, "id": "01R", "ts": "2026-11-29T10:00:00Z", "run": "php-01RUN", "project": "shop", "kind": "core.measure", "origin": {"lang": "php"},
            "payload": {"name": "GET /cart → 500", "method": "GET", "url": "http://127.0.0.1:8000/cart", "status": 500}
        }))
        .unwrap();
        let r = replay::from_event(&e).unwrap();
        // The server is PHP and Glint saw PHPUnit run: a PHPUnit test, and it says why.
        let ev = Evidence { ev: glint_core::detect::RunnerEvidence { runners: vec!["vitest".into(), "phpunit".into()], commands: vec![] }, ..Evidence::default() };
        let g = request_test(&r, None, &ev);
        assert_eq!(g.runner, "phpunit");
        assert_eq!(g.decided.unwrap().source, glint_core::detect::Source::Recorded);
        // The project's choice wins for a request test, whatever the server's language.
        let ev = Evidence { choice: Some("jest".into()), ..Evidence::default() };
        assert_eq!(request_test(&r, None, &ev).runner, "jest");
        // An explicit runner is not "decided".
        assert!(request_test(&r, Some("pytest"), &Evidence::default()).decided.is_none());
    }
}
