//! The values a failure's frames held (`frames[i].vars`, PROTOCOL.md §4), as one line an agent
//! reads at a glance: `at convert.py:6  currency='gbp'  amount=1250  ← make_entry(txn=Txn(…))`.

use glint_protocol::Envelope;
use serde_json::Value;

/// One line, at most this many characters.
const MAX: usize = 260;

fn base(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn pairs(vars: &serde_json::Map<String, Value>, sep: &str) -> String {
    vars.iter().filter_map(|(k, v)| v.as_str().map(|v| format!("{k}={v}"))).collect::<Vec<_>>().join(sep)
}

/// The values line of `e`, or `None` when no frame carries `vars`.
pub fn line(e: &Envelope) -> Option<String> {
    let frames = e.payload.get("frames")?.as_array()?;
    let mut with = frames.iter().filter(|f| f.get("vars").and_then(Value::as_object).is_some_and(|m| !m.is_empty()));
    let first = with.next()?;
    let vars = first["vars"].as_object()?;
    let file = first.get("file").and_then(Value::as_str).map(base).unwrap_or("?");
    let at = first.get("line").and_then(Value::as_u64).map(|l| format!("{file}:{l}")).unwrap_or_else(|| file.to_owned());
    let mut out = format!("at {at}  {}", pairs(vars, "  "));
    if let Some(caller) = with.next()
        && let Some(cv) = caller["vars"].as_object()
    {
        // What the failing frame already shows (the same object passed down) is not repeated.
        let fresh: serde_json::Map<String, Value> = cv.iter().filter(|(_, v)| !vars.values().any(|x| x == *v)).map(|(k, v)| (k.clone(), v.clone())).collect();
        let name = caller.get("fn").and_then(Value::as_str).unwrap_or("caller");
        if !fresh.is_empty() {
            out.push_str(&format!("  ← {name}({})", pairs(&fresh, ", ")));
        }
    }
    if out.chars().count() > MAX {
        out = format!("{}…", out.chars().take(MAX - 1).collect::<String>());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn innermost_values_then_the_callers() {
        let e: Envelope = serde_json::from_value(serde_json::json!({
            "v": 1, "id": "x", "ts": "2026-11-28T10:00:00Z", "run": "r", "project": "p", "kind": "core.exception",
            "payload": {"class": "KeyError", "message": "'gbp'", "frames": [
                {"file": "/s/node_modules/x.js", "line": 1, "vendor": true},
                {"file": "/s/fx/convert.py", "line": 6, "fn": "to_base", "vars": {"amount": "1250", "currency": "'gbp'"}},
                {"file": "/s/posting/entry.py", "line": 9, "fn": "make_entry", "vars": {"txn": "Txn(ref='C1', currency='gbp')"}}
            ]}
        }))
        .unwrap();
        assert_eq!(line(&e).unwrap(), "at convert.py:6  amount=1250  currency='gbp'  ← make_entry(txn=Txn(ref='C1', currency='gbp'))");
        let mut bare = e.clone();
        bare.payload["frames"][1].as_object_mut().unwrap().remove("vars");
        bare.payload["frames"][2].as_object_mut().unwrap().remove("vars");
        assert!(line(&bare).is_none());
    }
}
