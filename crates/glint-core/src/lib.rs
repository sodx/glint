//! Glint core: turns incoming envelopes into complete ones, persists them through a
//! [`Store`] and fans them out on a bus. Knows no transport, no storage engine and no
//! language.

pub mod agents;
pub mod control;
mod hub;
mod normalise;
pub mod config;
pub mod diff;
pub mod findings;
pub mod evals;
pub mod expect;
pub mod grouping;
pub mod project;
mod query;
pub mod redact;
pub mod values;

pub use control::{PauseInfo, PauseState, Resolution};
pub use hub::{Hub, HubConfig, ResumeError, SubmitError};
pub use normalise::Normaliser;
pub use query::Query;
pub use grouping::{Catalog, ProjectInfo, ProjectPrefs};
pub use redact::{RedactConfig, Redactor};

use glint_protocol::Envelope;

/// Persistence for envelopes. Implementations are synchronous; the hub calls them from a
/// blocking thread.
pub trait Store: Send + Sync + 'static {
    /// Persists a batch atomically, in order. Returns, per event, whether it was stored now:
    /// `false` for an id already stored (a client retry), whose first copy wins.
    fn insert(&self, events: &[Envelope]) -> Result<Vec<bool>, StoreError>;
    /// Events matching `q`, oldest first, at most `q.limit` of the newest matches.
    fn query(&self, q: &Query) -> Result<Vec<Envelope>, StoreError>;
    /// One event by id.
    fn get(&self, id: &str) -> Result<Option<Envelope>, StoreError>;
    /// The most recently active runs, newest first.
    fn runs(&self, f: &RunFilter) -> Result<Vec<RunSummary>, StoreError>;
    /// Failures grouped by signature ([`grouping::signature`]), most recently seen first.
    fn problems(&self, _f: &ProblemFilter) -> Result<Vec<Problem>, StoreError> {
        Ok(Vec::new())
    }
    /// `(project, signature)` of every problem seen since `since`.
    fn problem_keys(&self, _since: chrono::DateTime<chrono::Utc>) -> Result<Vec<(String, String)>, StoreError> {
        Ok(Vec::new())
    }
    /// What the project menu remembers per project (pinned, hidden).
    fn project_prefs(&self) -> Result<std::collections::HashMap<String, grouping::ProjectPrefs>, StoreError> {
        Ok(Default::default())
    }
    fn set_project_prefs(&self, _project: &str, _prefs: &grouping::ProjectPrefs) -> Result<(), StoreError> {
        Ok(())
    }
    /// Deletes every event of these projects; returns how many.
    fn clear_projects(&self, _projects: &[String]) -> Result<u64, StoreError> {
        Ok(0)
    }
    /// Records what agents did with Glint (see [`agents`]). Stores that don't keep it ignore it.
    fn record_activity(&self, _activity: &[agents::Activity]) -> Result<(), StoreError> {
        Ok(())
    }
    /// Agent activity since `since`, oldest first, with `error_events` filled in and, where the
    /// agent named no project, the project of the first event it read.
    fn activity_since(&self, _since: chrono::DateTime<chrono::Utc>) -> Result<Vec<agents::Activity>, StoreError> {
        Ok(Vec::new())
    }
    /// Program failures since `since`, oldest first (not an agent's own failed tool calls).
    fn failures_since(&self, _since: chrono::DateTime<chrono::Utc>) -> Result<Vec<agents::Failure>, StoreError> {
        Ok(Vec::new())
    }
    /// `(agent, session, event id)` for every event an agent's session saw since `since`, oldest
    /// first.
    fn session_reads(&self, _since: chrono::DateTime<chrono::Utc>) -> Result<Vec<(String, String, String)>, StoreError> {
        Ok(Vec::new())
    }
    /// Which events of `run` agents saw, first time per event, agent and way.
    fn reads_in_run(&self, _run: &str) -> Result<Vec<agents::EventRead>, StoreError> {
        Ok(Vec::new())
    }

    /// Saves eval cases (see [`evals`]). A call already saved in the same dataset is skipped.
    /// Returns how many were new. Stores without datasets refuse.
    fn eval_add(&self, _cases: &[evals::EvalCase]) -> Result<usize, StoreError> {
        Err(StoreError::Backend("this store keeps no eval datasets".into()))
    }
    /// Cases of `dataset` (optionally of one project), oldest first.
    fn eval_list(&self, _dataset: &str, _project: Option<&str>) -> Result<Vec<evals::EvalCase>, StoreError> {
        Ok(Vec::new())
    }
    /// Every dataset, most recently added to first.
    fn eval_datasets(&self, _project: Option<&str>) -> Result<Vec<evals::DatasetSummary>, StoreError> {
        Ok(Vec::new())
    }
    /// Removes cases of `dataset` by case id (or the whole dataset when `ids` is empty).
    /// Returns how many went.
    fn eval_remove(&self, _dataset: &str, _ids: &[String]) -> Result<usize, StoreError> {
        Ok(0)
    }

    /// Saves a test command that passed and marks the failures recorded while it ran, in
    /// `projects`, as expected in it (see [`TestRun`]). Returns how many were marked.
    fn mark_test_run(&self, _t: &TestRun, _projects: &[String]) -> Result<u64, StoreError> {
        Ok(0)
    }
    /// Passing test runs with the failures inside them, newest first.
    fn test_runs(&self, _f: &TestRunFilter) -> Result<Vec<TestRun>, StoreError> {
        Ok(Vec::new())
    }
}

/// A test command that passed (it exited 0) while programs recorded failures: a mock server
/// answering 500, a stub that throws on purpose. Those failures are expected in tests: they stay
/// out of the status line and Problems and are listed on the test run instead. A signature never
/// seen in an earlier passing test run of the project is marked [`TestFailure::new`]: a test may
/// pass while checking the wrong thing.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TestRun {
    /// The id of the event that started it (an agent's tool call).
    pub id: String,
    pub project: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    pub started: String,
    pub ended: String,
    /// Who ran it (`claude-code`).
    pub source: String,
    /// The coding agent's session, when an agent ran it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// One entry per signature, newest first.
    #[serde(default)]
    pub failures: Vec<TestFailure>,
    /// The runs those failures came from.
    #[serde(default)]
    pub runs: Vec<String>,
}

/// Failures with one signature inside a passing test run.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TestFailure {
    pub signature: String,
    pub title: String,
    pub kind: String,
    pub count: u64,
    pub last_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Never seen in an earlier passing test run of this project.
    pub new: bool,
}

/// Which test runs [`Store::test_runs`] lists.
#[derive(Debug, Clone, Default)]
pub struct TestRunFilter {
    /// Test runs of these projects; all when empty.
    pub projects: Vec<String>,
    /// Only this one.
    pub id: Option<String>,
    /// Only those with a failure from this run.
    pub run: Option<String>,
    pub limit: usize,
}

/// Which runs [`Store::runs`] lists.
#[derive(Debug, Clone, Default)]
pub struct RunFilter {
    /// Runs of these projects; all when empty.
    pub projects: Vec<String>,
    /// `Some(false)`: program runs only; `Some(true)`: agent sessions only; `None`: both.
    pub agents: Option<bool>,
    /// Only runs of this W3C trace (32 hex digits): a browser page and the requests it made
    /// (`meta.trace`, PROTOCOL.md §7.4).
    pub trace: Option<String>,
    pub limit: usize,
}

impl RunFilter {
    pub fn project(project: Option<&str>, limit: usize) -> Self {
        Self { projects: project.map(|p| vec![p.to_owned()]).unwrap_or_default(), agents: None, trace: None, limit }
    }
}

/// Which problems [`Store::problems`] lists.
#[derive(Debug, Clone, Default)]
pub struct ProblemFilter {
    /// Problems of these projects; all when empty.
    pub projects: Vec<String>,
    /// Only problems seen since then.
    pub since: Option<chrono::DateTime<chrono::Utc>>,
    /// Only this signature.
    pub signature: Option<String>,
    /// `false` (the default): leave out failures expected in passing test runs ([`TestRun`]);
    /// `true`: only those.
    pub expected: bool,
    pub limit: usize,
}

/// Failures with one signature: one problem, however often it happened.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Problem {
    pub signature: String,
    pub project: String,
    /// `KeyError: 'sku'`: the newest occurrence's class and message, else its message.
    pub title: String,
    /// The kind of event that failed (`core.exception`, `core.log`, `sql.query`, …).
    pub kind: String,
    pub count: u64,
    /// Runs it happened in.
    pub runs: u64,
    pub first: String,
    pub last: String,
    /// The newest occurrence and its run.
    pub last_id: String,
    pub last_run: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub system: bool,
    /// Its newest occurrence was caught and logged by the program (`meta.handled`): a failure, not
    /// a crash.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub handled: bool,
}

/// One run (a process, request, test or agent session) at a glance.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct RunSummary {
    pub run: String,
    pub project: String,
    pub first: String,
    pub last: String,
    pub events: u64,
    /// Program failures in it (not an agent's failed tool calls), without those expected in a
    /// passing test run.
    pub errors: u64,
    /// Failures in it that a passing test run expected ([`TestRun`]).
    #[serde(skip_serializing_if = "is_zero")]
    pub expected: u64,
    /// `request`, `job`, `script`, `browser` or `agent` ([`grouping::run_kind`]).
    pub kind: String,
    /// Every event in it came from a coding agent: an agent session.
    #[serde(skip)]
    pub agent: bool,
    /// Where its first event came from: what tells projects apart ([`grouping::catalog`]).
    #[serde(skip)]
    pub cwd: Option<String>,
    #[serde(skip)]
    pub host: Option<String>,
    #[serde(skip)]
    pub pid: Option<u32>,
    #[serde(skip)]
    pub runtime: Option<String>,
    #[serde(skip)]
    pub worktree: Option<String>,
    /// Id of the newest event in the run, a cursor for queries.
    pub last_id: String,
    /// The calling file of the run's first event: what tells runs of one language apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The run's first log line (e.g. `GET /checkout/8`), when it starts with one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// What the run did, when it says so: the name of its root `core.measure` (a request run ends
    /// with one, e.g. `POST /checkout`), else the label of its first event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The W3C trace it belongs to (`meta.trace` of its first or root event): a browser page run
    /// and the server requests that page made share one (PROTOCOL.md §7.4).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<String>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if passes a reference
fn is_zero(n: &u64) -> bool {
    *n == 0
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("storage backend: {0}")]
    Backend(String),
    #[error("stored event is unreadable: {0}")]
    Corrupt(String),
}
