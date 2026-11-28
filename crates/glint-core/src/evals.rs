//! Eval datasets: recorded `llm.call` events saved as cases, so a failure seen once can be
//! exported and replayed against another model. A case copies the call's input when it is
//! added, so it outlives the event's retention.

use glint_protocol::Envelope;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What the person saving a case thinks of the recorded answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Label {
    /// The recorded answer is wrong: the case is a regression to fix.
    Fail,
    /// The recorded answer is right: the case guards against a regression.
    Pass,
    #[default]
    Unlabeled,
}

impl Label {
    pub fn as_str(self) -> &'static str {
        match self {
            Label::Fail => "fail",
            Label::Pass => "pass",
            Label::Unlabeled => "unlabeled",
        }
    }

    pub fn parse(s: &str) -> Option<Label> {
        match s {
            "fail" => Some(Label::Fail),
            "pass" => Some(Label::Pass),
            "unlabeled" | "" => Some(Label::Unlabeled),
            _ => None,
        }
    }
}

/// One saved LLM call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvalCase {
    pub id: String,
    pub dataset: String,
    pub project: String,
    /// Id of the `llm.call` event it was made from.
    pub source_event: String,
    /// RFC 3339, when the case was saved.
    pub created: String,
    /// What was sent: `{provider?, model?, system?, messages, tools?, params?}`.
    pub input: Value,
    /// What came back, when anything did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<Value>,
    pub label: Label,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl EvalCase {
    /// A case from an `llm.call` event, or why it can't be one.
    pub fn from_call(e: &Envelope, dataset: &str, label: Label, note: Option<String>) -> Result<EvalCase, String> {
        if e.kind != "llm.call" {
            return Err(format!("{} is a {}, not an llm.call", e.id, e.kind));
        }
        let p = &e.payload;
        if p.get("messages").is_none_or(Value::is_null) && p.get("system").is_none_or(Value::is_null) {
            return Err(format!("{} has no recorded input (messages)", e.id));
        }
        let mut input = json!({});
        for key in ["provider", "model", "system", "messages", "tools", "params"] {
            if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
                input[key] = v.clone();
            }
        }
        let mut reference = json!({});
        for key in ["output", "stop_reason", "error", "usage", "latency_ms", "cost_usd", "response_model"] {
            if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
                reference[key] = v.clone();
            }
        }
        let reference = reference.as_object().is_some_and(|o| !o.is_empty()).then_some(reference);
        Ok(EvalCase {
            id: ulid::Ulid::new().to_string(),
            dataset: dataset.to_owned(),
            project: e.project.clone(),
            source_event: e.id.clone(),
            created: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            input,
            reference,
            label,
            note: note.filter(|n| !n.is_empty()),
        })
    }

    /// The case as one line of the export format (JSONL).
    pub fn export_line(&self) -> Value {
        let mut v = json!({
            "id": self.id,
            "input": self.input,
            "label": self.label.as_str(),
            "source": { "event": self.source_event, "project": self.project, "dataset": self.dataset },
        });
        if let Some(r) = &self.reference {
            v["reference"] = r.clone();
        }
        if let Some(n) = &self.note {
            v["note"] = json!(n);
        }
        v
    }
}

/// One dataset at a glance.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DatasetSummary {
    pub dataset: String,
    pub cases: u64,
    pub fail: u64,
    pub pass: u64,
    /// When the newest case was saved.
    pub last: String,
}

/// Why a recorded call looks like a failure worth saving, if it does: it failed, or it ran out
/// of tokens. Calls a human or agent annotated are found by the caller.
pub fn failure_reason(e: &Envelope) -> Option<String> {
    if e.kind != "llm.call" {
        return None;
    }
    let p = &e.payload;
    if let Some(err) = p.get("error").filter(|v| !v.is_null()) {
        let msg = err.as_str().map_or_else(|| err.to_string(), str::to_owned);
        return Some(format!("error: {}", msg.chars().take(120).collect::<String>()));
    }
    let reasons: Vec<&str> = match p.get("stop_reason") {
        Some(Value::String(s)) => vec![s.as_str()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    reasons
        .into_iter()
        .find(|r| matches!(*r, "max_tokens" | "length" | "max_output_tokens" | "content_filter" | "refusal"))
        .map(|r| format!("stopped: {r}"))
}

/// Dataset names are path- and URL-safe: letters, digits, `-`, `_`, `.`, 1–64 chars.
pub fn valid_dataset(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Normaliser;
    use glint_protocol::{BodyFormat, parse_body};

    fn ev(json: &str) -> Envelope {
        let inc = parse_body(json.as_bytes(), BodyFormat::Json).unwrap().remove(0).unwrap();
        Normaliser::new().normalise(inc, chrono::Utc::now())
    }

    #[test]
    fn case_copies_input_and_reference() {
        let e = ev(r#"{"kind":"llm.call","project":"shop","payload":{"provider":"anthropic","model":"m1",
            "system":"be brief","messages":[{"role":"user","content":"hi"}],"params":{"max_tokens":5},
            "output":[{"role":"assistant","content":"hel"}],"stop_reason":["max_tokens"],"usage":{"input":3,"output":5}}}"#);
        let c = EvalCase::from_call(&e, "smoke", Label::Fail, Some("cut off".into())).unwrap();
        assert_eq!(c.project, "shop");
        assert_eq!(c.input["model"], "m1");
        assert_eq!(c.input["params"]["max_tokens"], 5);
        assert!(c.input.get("output").is_none());
        assert_eq!(c.reference.as_ref().unwrap()["stop_reason"][0], "max_tokens");
        let line = c.export_line();
        assert_eq!(line["label"], "fail");
        assert_eq!(line["source"]["event"], e.id.as_str());
        assert_eq!(line["note"], "cut off");
    }

    #[test]
    fn only_llm_calls_with_input_become_cases() {
        let v = ev(r#"{"kind":"core.value","payload":{"value":1}}"#);
        assert!(EvalCase::from_call(&v, "d", Label::Unlabeled, None).is_err());
        let empty = ev(r#"{"kind":"llm.call","payload":{"model":"m"}}"#);
        assert!(EvalCase::from_call(&empty, "d", Label::Unlabeled, None).is_err());
    }

    #[test]
    fn failure_reasons() {
        let err = ev(r#"{"kind":"llm.call","payload":{"error":"rate limited"}}"#);
        assert_eq!(failure_reason(&err).unwrap(), "error: rate limited");
        let cut = ev(r#"{"kind":"llm.call","payload":{"stop_reason":"length"}}"#);
        assert_eq!(failure_reason(&cut).unwrap(), "stopped: length");
        let ok = ev(r#"{"kind":"llm.call","payload":{"stop_reason":["end_turn"]}}"#);
        assert!(failure_reason(&ok).is_none());
    }

    #[test]
    fn dataset_names() {
        assert!(valid_dataset("checkout-v2.1_bad"));
        assert!(!valid_dataset(""));
        assert!(!valid_dataset("../x"));
        assert!(!valid_dataset(".hidden"));
        assert!(!valid_dataset("a b"));
    }
}
