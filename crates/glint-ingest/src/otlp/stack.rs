//! `exception.stacktrace` text → frames, innermost first, each `{file, line, fn?, vendor}`.
//!
//! OpenTelemetry carries a stack as the runtime printed it, so each language's own format is read
//! here: Python tracebacks, JavaScript `at fn (file:line:col)`, Java and Kotlin
//! `at pkg.Class.method(File.java:42)`, .NET `at Ns.Type.Method() in /path/File.cs:line 42`, Go
//! (`runtime/debug.Stack`, panics: a function line, then a tab and `/path/file.go:42 +0x1d`) and
//! Ruby (`/path/app.rb:42:in 'method'`). Frames of libraries, the standard library and the
//! runtime are marked `vendor: true`, so the first frame without it is where the app's own code
//! failed.

use serde_json::{Value, json};

/// Frames of the first stack in `text` (for Java, the outer exception up to `Caused by:`).
pub fn frames(text: &str) -> Vec<Value> {
    let mut python = Vec::new();
    let mut out = Vec::new();
    let mut go_fn: Option<String> = None;
    for raw in text.lines() {
        let t = raw.trim();
        if t.starts_with("Caused by:") && !out.is_empty() {
            break; // Java: the cause's frames repeat the outer ones from here on.
        }
        // Python: `File "/app/x.py", line 42, in charge`.
        if let Some(rest) = t.strip_prefix("File \"")
            && let Some((file, rest)) = rest.split_once("\", line ")
        {
            let (num, func) = rest.split_once(", in ").unwrap_or((rest, ""));
            if let Ok(n) = num.trim().parse::<u64>() {
                python.push(frame(file, n, func.trim(), Lang::Python));
            }
            continue;
        }
        if let Some(rest) = t.strip_prefix("at ") {
            if let Some(f) = at_line(rest) {
                out.push(f);
            }
            go_fn = None;
            continue;
        }
        // Go: the location line follows its function line, indented with a tab.
        if raw.starts_with('\t') && t.contains(".go:") {
            if let Some(func) = go_fn.take() {
                let loc = t.split(" +0x").next().unwrap_or(t);
                if let Some((file, n)) = loc.rsplit_once(':')
                    && let Ok(n) = n.parse::<u64>()
                {
                    out.push(frame(file, n, &go_func(&func), Lang::Go));
                }
            }
            continue;
        }
        if let Some(f) = ruby_line(t) {
            out.push(f);
            go_fn = None;
            continue;
        }
        go_fn = (!raw.starts_with(char::is_whitespace) && t.ends_with(')') && !t.starts_with("goroutine ") && t.contains('(')).then(|| t.to_owned());
    }
    python.reverse(); // Python prints the innermost frame last.
    if python.is_empty() { out } else { python }
}

#[derive(Clone, Copy, PartialEq)]
enum Lang {
    Python,
    Js,
    Java,
    DotNet,
    Go,
    Ruby,
}

/// The rest of an `at …` line: .NET, Java/Kotlin or JavaScript.
fn at_line(rest: &str) -> Option<Value> {
    // .NET: `Shop.Cart.Total(Int32 id) in /src/Shop/Cart.cs:line 42`.
    if let Some((func, loc)) = rest.rsplit_once(" in ")
        && let Some((file, n)) = loc.rsplit_once(":line ")
    {
        let func = func.split('(').next().unwrap_or(func);
        return Some(frame(file, n.trim().parse().ok()?, func, Lang::DotNet));
    }
    // Java/Kotlin: `com.shop.Cart.total(Cart.java:42)`, maybe with a module: `app//…`, `java.base/…`.
    if let Some(open) = rest.find('(')
        && rest.ends_with(')')
        && open > 0
        && !rest[..open].ends_with(' ')
    {
        let qualified = rest[..open].rsplit('/').next().unwrap_or(&rest[..open]);
        let loc = &rest[open + 1..rest.len() - 1];
        let (file, n) = loc.rsplit_once(':')?;
        let n: u64 = n.parse().ok()?;
        return Some(frame(&java_path(qualified, file), n, qualified, Lang::Java));
    }
    // JavaScript: `renderTotal (/app/src/cart.ts:88:12)` or `/app/src/cart.ts:88:12`.
    let (func, loc) = match rest.rsplit_once(" (") {
        Some((f, l)) => (f, l.trim_end_matches(')')),
        None => ("", rest),
    };
    let mut parts = loc.rsplitn(3, ':');
    let (_col, line_no, file) = (parts.next(), parts.next(), parts.next());
    let n = line_no?.parse::<u64>().ok()?;
    Some(frame(file?, n, func, Lang::Js))
}

/// `com.shop.Cart$Line.total` + `Cart.java` → `com/shop/Cart.java`: the path under the source
/// root, which the code map finds by suffix.
fn java_path(qualified: &str, file: &str) -> String {
    let class = qualified.rsplit_once('.').map_or("", |(c, _)| c);
    match class.rsplit_once('.') {
        Some((pkg, _)) if !pkg.is_empty() => format!("{}/{file}", pkg.replace('.', "/")),
        _ => file.to_owned(),
    }
}

/// `main.(*Cart).Total(0x1400012c000, {0x1, 0x2})` → `main.(*Cart).Total`.
fn go_func(line: &str) -> String {
    match line.rfind('(') {
        Some(i) if i > 0 => line[..i].to_owned(),
        _ => line.to_owned(),
    }
}

/// Ruby: `/app/cart.rb:42:in 'Cart#total'` (Ruby 3.4) or `` /app/cart.rb:42:in `total' ``,
/// maybe after `from ` (uncaught exceptions print the stack that way).
fn ruby_line(t: &str) -> Option<Value> {
    let t = t.strip_prefix("from ").unwrap_or(t);
    let (loc, func) = t.split_once(":in ")?;
    let (file, n) = loc.rsplit_once(':')?;
    if !file.ends_with(".rb") && !file.ends_with(".erb") && !file.ends_with(".rake") {
        return None;
    }
    // `'Cart#total'`, `` `total' ``, or the first line of `full_message`: `'Cart#total': boom (RuntimeError)`.
    let func = func.trim_start_matches(['\'', '`']);
    let func = func.split('\'').next().unwrap_or(func);
    Some(frame(file, n.parse().ok()?, func, Lang::Ruby))
}

fn frame(file: &str, line: u64, func: &str, lang: Lang) -> Value {
    let mut f = json!({ "file": file, "line": line, "vendor": vendor(file, func, lang) });
    if !func.is_empty() {
        f["fn"] = json!(func);
    }
    f
}

const JAVA_VENDOR: &[&str] = &[
    "java.", "javax.", "jakarta.", "jdk.", "sun.", "com.sun.", "kotlin.", "kotlinx.", "scala.", "org.springframework.",
    "org.apache.", "io.opentelemetry.", "io.netty.", "org.eclipse.jetty.", "ch.qos.", "org.slf4j.", "com.fasterxml.",
    "org.hibernate.", "reactor.", "io.micrometer.", "org.junit.", "com.zaxxer.", "okhttp3.", "io.grpc.", "io.ktor.",
    "io.undertow.", "io.vertx.", "io.quarkus.", "io.micronaut.", "com.google.", "org.glassfish.", "net.bytebuddy.",
];

fn vendor(file: &str, func: &str, lang: Lang) -> bool {
    match lang {
        Lang::Python | Lang::Js => ["site-packages", "dist-packages", "node_modules", "/lib/python", "node:"].iter().any(|v| file.contains(v)),
        Lang::Java => JAVA_VENDOR.iter().any(|p| func.starts_with(p)),
        Lang::DotNet => func.starts_with("System.") || func.starts_with("Microsoft.") || func.starts_with("lambda_method"),
        // Module cache, the Go root (Homebrew, the official installer) and the runtime itself.
        Lang::Go => {
            ["/pkg/mod/", "/libexec/src/", "/usr/local/go/src/", "/go/src/runtime/"].iter().any(|v| file.contains(v))
                || func.starts_with("runtime.")
                || func.starts_with("runtime/")
        }
        Lang::Ruby => ["/gems/", "/rubies/", "/lib/ruby/", "/vendor/bundle/", "<internal:"].iter().any(|v| file.contains(v)),
    }
}
