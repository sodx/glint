//! `glint eval`: eval datasets made of recorded LLM calls (glint_core::evals), from the shell.
//!
//! `list`, `add`, `export` and `rm` talk to glintd. `replay` sends each case's input to a model
//! (the user's own key, billed to them), records every answer as an `llm.call` in a new run
//! (parent: the recorded call) and prints the old outcome next to the new one.

use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::client::Client;

pub enum Cmd {
    List { dataset: Option<String>, project: Option<String>, json: bool },
    Add { dataset: String, ids: Vec<String>, label: Option<String>, note: Option<String> },
    Export { dataset: String, out: Option<std::path::PathBuf> },
    Rm { dataset: String, id: Option<String> },
    Replay(Replay),
}

pub struct Replay {
    pub dataset: String,
    pub model: String,
    pub provider: Option<String>,
    pub base_url: Option<String>,
    pub limit: Option<usize>,
    pub max_tokens: Option<u64>,
    pub yes: bool,
}

pub fn run(base: &str, cmd: Cmd) -> Result<(), String> {
    let base = base.trim_end_matches('/');
    let http = crate::client::builder().timeout_connect(Duration::from_secs(1)).timeout(Duration::from_secs(30)).build();
    let get = |path: &str| -> Result<Value, String> {
        http.get(&format!("{base}{path}"))
            .call()
            .map_err(|e| describe(base, e))?
            .into_json::<Value>()
            .map_err(|e| format!("unexpected answer from glintd: {e}"))
    };
    match cmd {
        Cmd::List { dataset: None, project, json } => {
            let v = get(&format!("/v1/evals{}", project.map(|p| format!("?project={}", enc(&p))).unwrap_or_default()))?;
            if json {
                println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
                return Ok(());
            }
            let ds = v["datasets"].as_array().cloned().unwrap_or_default();
            if ds.is_empty() {
                println!("No eval datasets yet. Save LLM calls with the glint_llm MCP tool (action=add) or `glint eval add <dataset> <event id>…`.");
            }
            for d in ds {
                println!(
                    "{:<24} {:>4} cases  {:>3} fail  {:>3} pass  last {}",
                    d["dataset"].as_str().unwrap_or("?"),
                    d["cases"],
                    d["fail"],
                    d["pass"],
                    d["last"].as_str().and_then(|s| s.get(..19)).unwrap_or("")
                );
            }
            Ok(())
        }
        Cmd::List { dataset: Some(d), project, json } => {
            let cases = cases(&get, &d, project.as_deref())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&cases).unwrap_or_default());
                return Ok(());
            }
            for c in &cases {
                let model = c.pointer("/input/model").and_then(Value::as_str).unwrap_or("?");
                println!(
                    "{} [{}] {model} — {}",
                    c["id"].as_str().unwrap_or("?"),
                    c["label"].as_str().unwrap_or("?"),
                    clip(&last_user(&c["input"]), 90)
                );
            }
            println!("{} case(s) in {d}", cases.len());
            Ok(())
        }
        Cmd::Add { dataset, ids, label, note } => {
            let body = json!({ "ids": ids, "label": label, "note": note });
            let v: Value = http
                .post(&format!("{base}/v1/evals/{}", enc(&dataset)))
                .send_json(body)
                .map_err(|e| describe(base, e))?
                .into_json()
                .map_err(|e| e.to_string())?;
            println!("Saved {} case(s) to {dataset}.", v["added"]);
            for s in v["skipped"].as_array().into_iter().flatten() {
                eprintln!("skipped: {}", s.as_str().unwrap_or_default());
            }
            Ok(())
        }
        Cmd::Export { dataset, out } => {
            let cases = cases(&get, &dataset, None)?;
            let mut text = String::new();
            for c in &cases {
                text.push_str(&c.to_string());
                text.push('\n');
            }
            match out {
                Some(path) => {
                    std::fs::write(&path, text).map_err(|e| format!("writing {}: {e}", path.display()))?;
                    eprintln!("Wrote {} case(s) to {}", cases.len(), path.display());
                }
                None => print!("{text}"),
            }
            Ok(())
        }
        Cmd::Rm { dataset, id } => {
            let mut url = format!("{base}/v1/evals/{}", enc(&dataset));
            if let Some(id) = &id {
                url.push_str(&format!("?id={}", enc(id)));
            }
            let v: Value = http.delete(&url).call().map_err(|e| describe(base, e))?.into_json().map_err(|e| e.to_string())?;
            println!("Removed {} case(s) from {dataset}.", v["removed"]);
            Ok(())
        }
        Cmd::Replay(r) => replay(base, &get, r),
    }
}

fn cases(get: &dyn Fn(&str) -> Result<Value, String>, dataset: &str, project: Option<&str>) -> Result<Vec<Value>, String> {
    let mut path = format!("/v1/evals/{}", enc(dataset));
    if let Some(p) = project {
        path.push_str(&format!("?project={}", enc(p)));
    }
    let v = get(&path)?;
    let cases = v["cases"].as_array().cloned().unwrap_or_default();
    if cases.is_empty() {
        return Err(format!("dataset {dataset} has no cases (see `glint eval list`)"));
    }
    Ok(cases)
}

// ---- replay

#[derive(Debug, Clone, Copy, PartialEq)]
enum Provider {
    Anthropic,
    /// OpenAI or any server that speaks its chat completions API (Ollama, vLLM, LM Studio, …).
    OpenAi,
}

/// A chat in the shape both providers accept: system text plus alternating user/assistant turns.
#[derive(Debug, PartialEq)]
struct Chat {
    system: Option<String>,
    turns: Vec<(String, String)>,
    /// What the recorded input had that replay leaves out (tools, images, tool results).
    dropped: Vec<String>,
}

fn chat(input: &Value) -> Chat {
    let mut system: Vec<String> = Vec::new();
    if let Some(s) = input.get("system") {
        let t = text_of(s);
        if !t.is_empty() {
            system.push(t);
        }
    }
    let mut turns: Vec<(String, String)> = Vec::new();
    let mut dropped = Vec::new();
    if input.get("tools").is_some_and(|t| !t.is_null()) {
        dropped.push("tool definitions".to_owned());
    }
    for m in input.get("messages").and_then(Value::as_array).into_iter().flatten() {
        let role = m.get("role").and_then(Value::as_str).unwrap_or("user");
        let body = m.get("parts").or_else(|| m.get("content")).unwrap_or(&Value::Null);
        let text = text_of(body);
        match role {
            "system" | "developer" => system.push(text),
            "user" | "assistant" => {
                if text.is_empty() {
                    dropped.push(format!("an empty or non-text {role} message"));
                    continue;
                }
                match turns.last_mut() {
                    Some((r, t)) if r == role => {
                        t.push_str("\n\n");
                        t.push_str(&text);
                    }
                    _ => turns.push((role.to_owned(), text)),
                }
            }
            other => dropped.push(format!("a {other} message")),
        }
    }
    dropped.dedup();
    Chat { system: Some(system.join("\n\n")).filter(|s| !s.is_empty()), turns, dropped }
}

/// The text of a message body in any of the shapes instrumentations record.
fn text_of(c: &Value) -> String {
    match c {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .map(|p| match p {
                Value::String(s) => s.clone(),
                other if other.get("type").and_then(Value::as_str).is_none_or(|t| t == "text") => {
                    other.get("content").or_else(|| other.get("text")).map(text_of).unwrap_or_default()
                }
                _ => String::new(),
            })
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn last_user(input: &Value) -> String {
    chat(input).turns.iter().rev().find(|(r, _)| r == "user").map(|(_, t)| t.clone()).unwrap_or_default()
}

fn provider_for(r: &Replay) -> Result<Provider, String> {
    match r.provider.as_deref() {
        Some("anthropic") => Ok(Provider::Anthropic),
        Some("openai") => Ok(Provider::OpenAi),
        Some(other) => Err(format!("unknown provider `{other}` (anthropic or openai)")),
        None if r.model.starts_with("claude") => Ok(Provider::Anthropic),
        None => Ok(Provider::OpenAi),
    }
}

/// The request body for one case.
fn request(p: Provider, model: &str, c: &Chat, input: &Value, max_tokens: Option<u64>, official_openai: bool) -> Value {
    let params = input.get("params");
    let max = max_tokens.or_else(|| params.and_then(|p| p.get("max_tokens")).and_then(Value::as_u64)).unwrap_or(1024);
    let msgs: Vec<Value> = c.turns.iter().map(|(r, t)| json!({ "role": r, "content": t })).collect();
    let mut body = match p {
        Provider::Anthropic => {
            let mut b = json!({ "model": model, "max_tokens": max, "messages": msgs });
            if let Some(s) = &c.system {
                b["system"] = json!(s);
            }
            b
        }
        Provider::OpenAi => {
            let mut all = Vec::new();
            if let Some(s) = &c.system {
                all.push(json!({ "role": "system", "content": s }));
            }
            all.extend(msgs);
            let mut b = json!({ "model": model, "messages": all });
            b[if official_openai { "max_completion_tokens" } else { "max_tokens" }] = json!(max);
            b
        }
    };
    if let Some(t) = params.and_then(|p| p.get("temperature")).filter(|v| v.is_number()) {
        body["temperature"] = t.clone();
    }
    body
}

/// What came back, in llm.call terms.
#[derive(Debug, Default, PartialEq)]
struct Answer {
    text: String,
    stop: Option<String>,
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

fn parse_answer(p: Provider, v: &Value) -> Answer {
    match p {
        Provider::Anthropic => Answer {
            text: v["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|b| b["type"] == "text")
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            stop: v["stop_reason"].as_str().map(str::to_owned),
            input_tokens: v.pointer("/usage/input_tokens").and_then(Value::as_u64),
            output_tokens: v.pointer("/usage/output_tokens").and_then(Value::as_u64),
        },
        Provider::OpenAi => Answer {
            text: v.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or_default().to_owned(),
            stop: v.pointer("/choices/0/finish_reason").and_then(Value::as_str).map(str::to_owned),
            input_tokens: v.pointer("/usage/prompt_tokens").and_then(Value::as_u64),
            output_tokens: v.pointer("/usage/completion_tokens").and_then(Value::as_u64),
        },
    }
}

/// The recorded outcome, short: `ERROR …`, `max_tokens`, `end_turn`, or `?`.
fn old_outcome(reference: Option<&Value>) -> String {
    let Some(r) = reference else { return "?".into() };
    if let Some(e) = r.get("error").filter(|e| !e.is_null()) {
        return format!("ERROR {}", clip(e.as_str().unwrap_or("error"), 30));
    }
    match r.get("stop_reason") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","),
        _ => "ok".into(),
    }
}

fn replay(base: &str, get: &dyn Fn(&str) -> Result<Value, String>, r: Replay) -> Result<(), String> {
    let provider = provider_for(&r)?;
    let (default_url, key_var) = match provider {
        Provider::Anthropic => ("https://api.anthropic.com", "ANTHROPIC_API_KEY"),
        Provider::OpenAi => ("https://api.openai.com", "OPENAI_API_KEY"),
    };
    let api = r.base_url.clone().unwrap_or_else(|| default_url.to_owned());
    let api = api.trim_end_matches('/');
    let official_openai = provider == Provider::OpenAi && api.contains("api.openai.com");
    // A local OpenAI-compatible server needs no key; the real APIs do.
    let key = std::env::var(key_var).ok().filter(|k| !k.is_empty());
    if key.is_none() && r.base_url.is_none() {
        return Err(format!("{key_var} is not set (replay uses your own key; or pass --base-url for a local server)"));
    }

    let mut cases = cases(get, &r.dataset, None)?;
    if let Some(n) = r.limit {
        cases.truncate(n);
    }
    let chars: usize = cases.iter().map(|c| c["input"].to_string().len()).sum();
    eprintln!(
        "Replaying {} case(s) of {} against {} at {api}: about {} input tokens, sent with {}.",
        cases.len(),
        r.dataset,
        r.model,
        chars / 4,
        if key.is_some() { format!("your {key_var}") } else { "no key".into() }
    );
    if !r.yes && !confirm("Send them? [y/N] ")? {
        return Err("cancelled, nothing sent".into());
    }

    let http = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout(Duration::from_secs(300)).build();
    let glint = Client::new(base);
    let run = format!("eval:{}:{}:{}", r.dataset, r.model, chrono::Utc::now().format("%Y%m%dT%H%M%S"));
    let mut rows = Vec::new();
    let (mut ok, mut failed, mut recorded) = (0, 0, 0);
    for c in &cases {
        let input = &c["input"];
        let ch = chat(input);
        let case_id = c["id"].as_str().unwrap_or("?").to_owned();
        if ch.turns.is_empty() {
            rows.push((case_id, old_outcome(c.get("reference")), "skipped: no text messages".to_owned(), String::new()));
            continue;
        }
        let body = request(provider, &r.model, &ch, input, r.max_tokens, official_openai);
        let mut req = match provider {
            Provider::Anthropic => http.post(&format!("{api}/v1/messages")).set("anthropic-version", "2023-06-01"),
            Provider::OpenAi => http.post(&format!("{api}/v1/chat/completions")),
        };
        if let Some(k) = &key {
            req = match provider {
                Provider::Anthropic => req.set("x-api-key", k),
                Provider::OpenAi => req.set("Authorization", &format!("Bearer {k}")),
            };
        }
        let started = Instant::now();
        let res = req.send_json(body);
        let latency = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let (answer, error) = match res {
            Ok(resp) => match resp.into_json::<Value>() {
                Ok(v) => (parse_answer(provider, &v), None),
                Err(e) => (Answer::default(), Some(format!("unreadable answer: {e}"))),
            },
            Err(ureq::Error::Status(code, resp)) => {
                let v: Value = resp.into_json().unwrap_or_default();
                let msg = v.pointer("/error/message").and_then(Value::as_str).map_or_else(|| v.to_string(), str::to_owned);
                (Answer::default(), Some(format!("HTTP {code}: {msg}")))
            }
            Err(e) => (Answer::default(), Some(e.to_string())),
        };
        if error.is_some() {
            failed += 1;
        } else {
            ok += 1;
        }

        let mut payload = json!({
            "operation": "chat",
            "provider": if provider == Provider::Anthropic { "anthropic" } else { "openai" },
            "model": r.model,
            "messages": input.get("messages").cloned().unwrap_or(Value::Null),
            "output": [{ "role": "assistant", "content": answer.text }],
            "usage": { "input": answer.input_tokens, "output": answer.output_tokens },
            "latency_ms": latency,
            "eval": { "dataset": r.dataset, "case": case_id },
        });
        for key in ["system", "params"] {
            if let Some(v) = input.get(key).filter(|v| !v.is_null()) {
                payload[key] = v.clone();
            }
        }
        if let Some(s) = &answer.stop {
            payload["stop_reason"] = json!([s]);
        }
        if let Some(e) = &error {
            payload["error"] = json!(e);
        }
        let mut env = json!({
            "kind": "llm.call",
            "run": run,
            "project": c.pointer("/source/project").cloned().unwrap_or(Value::Null),
            "payload": payload,
            "meta": { "label": format!("eval {}", r.dataset), "level": if error.is_some() { "error" } else { "info" } },
        });
        if let Some(src) = c.pointer("/source/event").and_then(Value::as_str) {
            env["parent"] = json!(src);
        }
        if glint.post(&[env]).is_ok() {
            recorded += 1;
        }

        let new = match &error {
            Some(e) => format!("ERROR {}", clip(e, 40)),
            None => answer.stop.clone().unwrap_or_else(|| "ok".into()),
        };
        let mut detail = clip(&answer.text.replace('\n', " "), 60);
        if !ch.dropped.is_empty() {
            detail = format!("{detail} (left out: {})", ch.dropped.join(", "));
        }
        rows.push((case_id, old_outcome(c.get("reference")), format!("{new} {latency} ms"), detail));
    }

    println!("{:<28} {:<18} {:<26} answer", "case", "recorded", "replayed");
    for (id, old, new, detail) in &rows {
        println!("{id:<28} {:<18} {:<26} {detail}", clip(old, 18), clip(new, 26));
    }
    println!("{ok} answered, {failed} failed. Run {run}: {recorded} call(s) recorded in Glint (each one's parent is the recorded call).");
    Ok(())
}

fn confirm(prompt: &str) -> Result<bool, String> {
    eprint!("{prompt}");
    std::io::stderr().flush().ok();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).map_err(|e| e.to_string())?;
    Ok(matches!(line.trim(), "y" | "Y" | "yes"))
}

fn describe(base: &str, e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, resp) => {
            let v: Value = resp.into_json().unwrap_or_default();
            format!("glintd said HTTP {code}: {}", v["error"].as_str().unwrap_or("error"))
        }
        other => format!("could not reach glintd at {base}: {other}"),
    }
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_merges_turns_and_says_what_it_left_out() {
        let input = json!({
            "system": [{"type": "text", "content": "be brief"}],
            "tools": [{"name": "search"}],
            "messages": [
                {"role": "system", "content": "no jokes"},
                {"role": "user", "parts": [{"type": "text", "content": "hi"}, {"type": "image", "url": "x"}]},
                {"role": "user", "content": "again"},
                {"role": "assistant", "content": [{"type": "tool_call", "name": "search"}]},
                {"role": "tool", "content": "result"},
                {"role": "assistant", "content": "hello"}
            ]
        });
        let c = chat(&input);
        assert_eq!(c.system.as_deref(), Some("be brief\n\nno jokes"));
        assert_eq!(c.turns, vec![("user".into(), "hi\n\nagain".into()), ("assistant".into(), "hello".into())]);
        assert_eq!(c.dropped, vec!["tool definitions", "an empty or non-text assistant message", "a tool message"]);
    }

    #[test]
    fn requests_per_provider() {
        let input = json!({"system": "s", "messages": [{"role": "user", "content": "q"}], "params": {"max_tokens": 50, "temperature": 0.2}});
        let c = chat(&input);
        let a = request(Provider::Anthropic, "claude-x", &c, &input, None, false);
        assert_eq!(a, json!({"model": "claude-x", "max_tokens": 50, "system": "s", "messages": [{"role": "user", "content": "q"}], "temperature": 0.2}));
        let o = request(Provider::OpenAi, "gpt-x", &c, &input, Some(10), true);
        assert_eq!(o["messages"][0], json!({"role": "system", "content": "s"}));
        assert_eq!(o["max_completion_tokens"], 10);
        let local = request(Provider::OpenAi, "llama", &c, &input, None, false);
        assert_eq!(local["max_tokens"], 50);
    }

    #[test]
    fn answers_per_provider() {
        let a = parse_answer(
            Provider::Anthropic,
            &json!({"content": [{"type": "text", "text": "Paris"}], "stop_reason": "end_turn", "usage": {"input_tokens": 9, "output_tokens": 2}}),
        );
        assert_eq!(a, Answer { text: "Paris".into(), stop: Some("end_turn".into()), input_tokens: Some(9), output_tokens: Some(2) });
        let o = parse_answer(
            Provider::OpenAi,
            &json!({"choices": [{"message": {"content": "Paris"}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 9, "completion_tokens": 2}}),
        );
        assert_eq!(o.text, "Paris");
        assert_eq!(o.stop.as_deref(), Some("stop"));
    }

    #[test]
    fn recorded_outcomes() {
        assert_eq!(old_outcome(Some(&json!({"error": "rate limited"}))), "ERROR rate limited");
        assert_eq!(old_outcome(Some(&json!({"stop_reason": ["max_tokens"]}))), "max_tokens");
        assert_eq!(old_outcome(None), "?");
    }
}
