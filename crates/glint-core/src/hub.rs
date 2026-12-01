use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use glint_protocol::{Envelope, IncomingEnvelope, Meta, Origin};
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout_at};

use crate::control::{Control, PauseInfo, Resolution, ResolveError};
use crate::grouping::{Catalog, ProjectPrefs};
use crate::project::ProjectResolver;
use crate::{Normaliser, Problem, ProblemFilter, Query, RunFilter, RunSummary, Store, StoreError};

#[derive(Debug, Clone)]
pub struct HubConfig {
    /// Most events written in one transaction.
    pub batch_max: usize,
    /// Longest an event waits for its batch to fill.
    pub batch_window: Duration,
    /// Submissions queued for the writer before `submit` waits.
    pub queue: usize,
    /// Events a slow live subscriber may fall behind before it skips ahead.
    pub bus: usize,
}

impl Default for HubConfig {
    fn default() -> Self {
        Self {
            batch_max: 1000,
            batch_window: Duration::from_millis(5),
            queue: 1024,
            bus: 4096,
        }
    }
}

/// The hub every adapter writes into and every reader reads from. Events are persisted
/// first and published second, so anything seen on the bus can also be queried.
#[derive(Clone)]
pub struct Hub {
    inner: Arc<Inner>,
}

struct Inner {
    store: Arc<dyn Store>,
    tx: mpsc::Sender<Job>,
    bus: broadcast::Sender<Arc<Envelope>>,
    normaliser: Mutex<Normaliser>,
    control: Control,
    /// Crashes of system tools are dropped unless this is on (settings: `system_crashes`).
    system_crashes: std::sync::atomic::AtomicBool,
    /// The project catalog, rebuilt when older than [`CATALOG_TTL`].
    catalog: Mutex<Option<(std::time::Instant, Arc<Catalog>)>>,
    resolver: Arc<Mutex<ProjectResolver>>,
    /// Findings per project, rebuilt when older than [`FINDINGS_TTL`].
    findings: Mutex<std::collections::HashMap<String, Cached<Vec<crate::findings::Finding>>>>,
}

/// A value and when it was computed.
type Cached<T> = (std::time::Instant, Arc<T>);

/// How long the project catalog is reused before it is built again.
const CATALOG_TTL: Duration = Duration::from_secs(3);
/// How old a catalog may be for folding project names into queries.
const FOLD_TTL: Duration = Duration::from_secs(30);
/// How long a project's findings are reused: they read a week of runs.
const FINDINGS_TTL: Duration = Duration::from_secs(20);

/// One `submit` call: its events and who to tell once they are stored.
struct Job {
    events: Vec<Envelope>,
    done: oneshot::Sender<Result<(), String>>,
}

#[derive(Debug, thiserror::Error)]
pub enum ResumeError {
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    #[error(transparent)]
    Submit(#[from] SubmitError),
}

#[derive(Debug, thiserror::Error)]
pub enum SubmitError {
    #[error("the event writer has stopped")]
    Closed,
    /// The writer's queue is full: the events were not taken. Clients drop them (HTTP 429).
    #[error("glint is busy storing events; these were dropped")]
    Busy,
    #[error("events were not stored: {0}")]
    NotStored(String),
}

impl Hub {
    /// Starts the writer task. It ends once every clone of the returned hub is dropped and
    /// the queue is drained.
    pub fn start(store: Arc<dyn Store>, cfg: HubConfig) -> (Hub, JoinHandle<()>) {
        let (tx, rx) = mpsc::channel(cfg.queue);
        let (bus, _) = broadcast::channel(cfg.bus);
        let writer = tokio::spawn(write_loop(store.clone(), rx, bus.clone(), cfg));
        let hub = Hub {
            inner: Arc::new(Inner {
                store,
                tx,
                bus,
                normaliser: Mutex::new(Normaliser::new()),
                control: Control::new(),
                system_crashes: std::sync::atomic::AtomicBool::new(false),
                catalog: Mutex::new(None),
                resolver: Arc::new(Mutex::new(ProjectResolver::default())),
                findings: Mutex::new(std::collections::HashMap::new()),
            }),
        };
        (hub, writer)
    }

    /// Replaces the secrets redaction rules for events normalised from now on.
    pub fn set_redactor(&self, r: Arc<crate::Redactor>) {
        self.inner.normaliser.lock().unwrap_or_else(|p| p.into_inner()).set_redactor(r);
    }

    /// Completes envelopes with server defaults, in order.
    pub fn normalise(&self, incoming: Vec<IncomingEnvelope>) -> Vec<Envelope> {
        let now = Utc::now();
        let mut n = self.inner.normaliser.lock().unwrap_or_else(|p| p.into_inner());
        incoming.into_iter().map(|e| n.normalise(e, now)).collect()
    }

    /// Stores and then publishes `events`. Returns once they are durable, so a read
    /// issued afterwards sees them. Concurrent submissions share one transaction.
    pub async fn submit(&self, mut events: Vec<Envelope>) -> Result<(), SubmitError> {
        // A system tool's own crash (the normaliser marks it `origin.system`) is not the user's
        // problem: left out unless the settings ask for it.
        if !self.inner.system_crashes.load(std::sync::atomic::Ordering::Relaxed) {
            events.retain(|e| e.origin.extra.get("system") != Some(&Value::Bool(true)));
        }
        if events.is_empty() {
            return Ok(());
        }
        let pauses: Vec<PauseInfo> = events
            .iter()
            .filter(|e| e.kind == "ctl.pause")
            .map(PauseInfo::from_event)
            .collect();
        let (done, stored) = oneshot::channel();
        // A full queue answers at once instead of holding every request's body in memory until
        // the writer catches up.
        self.inner.tx.try_send(Job { events, done }).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => SubmitError::Busy,
            mpsc::error::TrySendError::Closed(_) => SubmitError::Closed,
        })?;
        stored
            .await
            .map_err(|_| SubmitError::Closed)?
            .map_err(SubmitError::NotStored)?;
        // Registered only once stored, so a pause is never waitable without its event.
        for p in pauses {
            self.inner.control.register(p);
        }
        Ok(())
    }

    /// The control plane: paused programs.
    pub fn control(&self) -> &Control {
        &self.inner.control
    }

    /// Answers a pause and records the answer as a `ctl.resume` event aimed at it. `by` says
    /// who answered (`ui`, `mcp`, `api`).
    pub async fn resume(&self, id: &str, r: Resolution, by: &str) -> Result<PauseInfo, ResumeError> {
        let info = self.inner.control.resolve(id, r.clone())?;
        let mut payload = serde_json::to_value(&r).unwrap_or(Value::Null);
        payload["target"] = json!(id);
        payload["by"] = json!(by);
        let event = IncomingEnvelope {
            v: None,
            id: None,
            ts: None,
            run: Some(info.run.clone()),
            parent: None,
            project: Some(info.project.clone()),
            origin: Origin { lang: Some("glint".into()), sdk: Some(format!("glintd/{}", env!("CARGO_PKG_VERSION"))), ..Origin::default() },
            kind: "ctl.resume".into(),
            payload,
            meta: Meta::default(),
        };
        let events = self.normalise(vec![event]);
        self.submit(events).await?;
        Ok(info)
    }

    /// Records crashes of system tools from now on, or leaves them out (the default).
    pub fn set_system_crashes(&self, on: bool) {
        self.inner.system_crashes.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Runs of `project` (with the names folded into it), newest first. `agents`: see
    /// [`RunFilter::agents`].
    pub async fn runs(&self, project: Option<String>, limit: usize) -> Result<Vec<RunSummary>, StoreError> {
        self.runs_of(project, None, limit).await
    }

    pub async fn runs_of(&self, project: Option<String>, agents: Option<bool>, limit: usize) -> Result<Vec<RunSummary>, StoreError> {
        self.runs_where(project, agents, None, limit).await
    }

    /// [`Hub::runs_of`], only runs of one trace when `trace` is given (a page and its requests).
    pub async fn runs_where(&self, project: Option<String>, agents: Option<bool>, trace: Option<String>, limit: usize) -> Result<Vec<RunSummary>, StoreError> {
        let projects = match project {
            Some(p) => self.members(&p).await?,
            None => Vec::new(),
        };
        let store = self.inner.store.clone();
        let f = RunFilter { projects, agents, trace, limit };
        tokio::task::spawn_blocking(move || store.runs(&f))
            .await
            .map_err(|e| StoreError::Backend(e.to_string()))?
    }

    /// Every project with what the project menu shows (see [`crate::grouping::catalog`]).
    pub async fn catalog(&self) -> Result<Arc<Catalog>, StoreError> {
        self.catalog_within(CATALOG_TTL).await
    }

    async fn catalog_within(&self, ttl: Duration) -> Result<Arc<Catalog>, StoreError> {
        if let Some((at, c)) = self.inner.catalog.lock().unwrap_or_else(|p| p.into_inner()).as_ref()
            && at.elapsed() < ttl
        {
            return Ok(c.clone());
        }
        let store = self.inner.store.clone();
        let resolver = self.inner.resolver.clone();
        let c = tokio::task::spawn_blocking(move || -> Result<Catalog, StoreError> {
            let runs = store.runs(&RunFilter { projects: Vec::new(), agents: None, trace: None, limit: usize::MAX })?;
            let since = Utc::now() - chrono::Duration::days(crate::grouping::OPEN_DAYS);
            let problems = store.problem_keys(since)?;
            let prefs = store.project_prefs()?;
            let mut r = resolver.lock().unwrap_or_else(|p| p.into_inner());
            Ok(crate::grouping::catalog(&runs, &problems, &prefs, &mut |d| r.resolve(d).map(|x| x.project)))
        })
        .await
        .map_err(|e| StoreError::Backend(e.to_string()))??;
        let c = Arc::new(c);
        *self.inner.catalog.lock().unwrap_or_else(|p| p.into_inner()) = Some((std::time::Instant::now(), c.clone()));
        Ok(c)
    }

    /// The names whose events make up `project`: itself, and those folded into it.
    pub async fn members(&self, project: &str) -> Result<Vec<String>, StoreError> {
        Ok(self.catalog_within(FOLD_TTL).await?.members(project))
    }

    /// The project menu changed or events were deleted: build the catalog again on next use.
    pub fn forget_catalog(&self) {
        *self.inner.catalog.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// Problems (failures grouped by signature) of `project`, or of every project.
    pub async fn problems(&self, project: Option<String>, mut f: ProblemFilter) -> Result<Vec<Problem>, StoreError> {
        if let Some(p) = project {
            f.projects = self.members(&p).await?;
        }
        let store = self.inner.store.clone();
        tokio::task::spawn_blocking(move || store.problems(&f))
            .await
            .map_err(|e| StoreError::Backend(e.to_string()))?
    }

    /// A run against the last passing run of the same thing (`base`: that run instead), see
    /// [`crate::diff`]. `None` when the run is unknown.
    pub async fn run_diff(&self, run: String, base: Option<String>, project: Option<String>) -> Result<Option<crate::diff::RunDiff>, StoreError> {
        use crate::diff;
        let project = match project {
            Some(p) => p,
            None => match self.query(Query { run: Some(run.clone()), limit: Some(1), ..Query::default() }).await?.pop() {
                Some(e) => e.project,
                None => return Ok(None),
            },
        };
        let projects = self.members(&project).await?;
        self.blocking(move |store| {
            let runs = store.runs(&RunFilter { projects: projects.clone(), agents: Some(false), trace: None, limit: 5000 })?;
            let Some(r) = runs.iter().find(|x| x.run == run) else { return Ok(None) };
            let events = |id: &str| {
                let (first, rest) = projects.split_first().map_or((None, Vec::new()), |(f, r)| (Some(f.clone()), r.to_vec()));
                store.query(&Query { project: first, also: rest, run: Some(id.to_owned()), limit: Some(diff::EVENTS_PER_RUN), ..Query::default() })
            };
            let a = events(&r.run)?;
            let (b, asked) = match &base {
                Some(id) => match runs.iter().find(|x| &x.run == id) {
                    Some(b) => (Some(b), true),
                    None => return Ok(Some(diff::without_base(r, &a, format!("no run {id} in this project")))),
                },
                None => (diff::find_base(r, &runs), false),
            };
            let Some(b) = b else {
                let why = if diff::identity(r).is_none() {
                    "runs of this kind are not compared"
                } else {
                    "no passing run of the same thing in this project"
                };
                return Ok(Some(diff::without_base(r, &a, why)));
            };
            let bev = events(&b.run)?;
            let mut d = diff::diff(r, &a, b, &bev);
            if asked {
                d.base_is = Some("asked");
            }
            Ok(Some(d))
        })
        .await
    }

    /// Findings of `project` over the last [`crate::findings::DAYS`] days (see
    /// [`crate::findings`]), newest first. Reused for a few seconds.
    pub async fn findings(&self, project: String) -> Result<Arc<Vec<crate::findings::Finding>>, StoreError> {
        if let Some((at, f)) = self.inner.findings.lock().unwrap_or_else(|p| p.into_inner()).get(&project)
            && at.elapsed() < FINDINGS_TTL
        {
            return Ok(f.clone());
        }
        let projects = self.members(&project).await?;
        let list = self
            .blocking(move |store| {
                let since = Utc::now() - chrono::Duration::days(crate::findings::DAYS);
                let cut = since.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                let runs: Vec<RunSummary> = store
                    .runs(&RunFilter { projects: projects.clone(), agents: Some(false), trace: None, limit: 3000 })?
                    .into_iter()
                    .filter(|r| r.first >= cut)
                    .collect();
                let (first, rest) = projects.split_first().map_or((None, Vec::new()), |(f, r)| (Some(f.clone()), r.to_vec()));
                let q = |kind: &str, failures: bool| Query {
                    project: first.clone(),
                    also: rest.clone(),
                    kind: (!kind.is_empty()).then(|| kind.to_owned()),
                    failures,
                    limit: Some(Query::MAX_LIMIT),
                    ..Query::default()
                };
                let recent = |v: Vec<Envelope>| v.into_iter().filter(|e| e.ts >= since).collect::<Vec<_>>();
                let sql = recent(store.query(&q("sql.query", false))?);
                let roots: Vec<Envelope> = recent(store.query(&q("core.measure", false))?).into_iter().filter(|e| e.parent.is_none()).collect();
                let failures = recent(store.query(&q("", true))?);
                let edits: Vec<chrono::DateTime<Utc>> = recent(store.query(&q("agent.tool_call", false))?)
                    .into_iter()
                    .filter(|e| e.payload.get("tool").and_then(Value::as_str).is_some_and(|t| matches!(t, "Edit" | "Write" | "MultiEdit" | "NotebookEdit")))
                    .map(|e| e.ts)
                    .collect();
                let modified = |f: &str| std::fs::metadata(f).and_then(|m| m.modified()).ok().map(chrono::DateTime::<Utc>::from);
                Ok(crate::findings::findings(&crate::findings::Input { runs: &runs, sql: &sql, roots: &roots, failures: &failures, edits: &edits, modified: &modified }))
            })
            .await?;
        let list = Arc::new(list);
        self.inner.findings.lock().unwrap_or_else(|p| p.into_inner()).insert(project, (std::time::Instant::now(), list.clone()));
        Ok(list)
    }

    /// What was chosen for a project (pinned, hidden, its test runner); defaults when nothing.
    pub async fn project_prefs(&self, project: &str) -> Result<ProjectPrefs, StoreError> {
        let store = self.inner.store.clone();
        let project = project.to_owned();
        tokio::task::spawn_blocking(move || store.project_prefs().map(|m| m.get(&project).cloned().unwrap_or_default()))
            .await
            .map_err(|e| StoreError::Backend(e.to_string()))?
    }

    /// Pins or hides a project in the menu.
    pub async fn set_project_prefs(&self, project: String, prefs: ProjectPrefs) -> Result<(), StoreError> {
        let store = self.inner.store.clone();
        let r = tokio::task::spawn_blocking(move || store.set_project_prefs(&project, &prefs))
            .await
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        self.forget_catalog();
        r
    }

    /// Deletes every event of `project` and of the names folded into it.
    pub async fn clear_project(&self, project: &str) -> Result<u64, StoreError> {
        let names = self.members(project).await?;
        let store = self.inner.store.clone();
        let r = tokio::task::spawn_blocking(move || store.clear_projects(&names))
            .await
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        self.forget_catalog();
        r
    }

    /// Records agent activity. Never fails the caller: losing a statistic is fine.
    pub async fn record_activity(&self, activity: Vec<crate::agents::Activity>) {
        if activity.is_empty() {
            return;
        }
        let store = self.inner.store.clone();
        let list: Vec<_> = activity.into_iter().map(crate::agents::Activity::bounded).collect();
        match tokio::task::spawn_blocking(move || store.record_activity(&list)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!(%e, "agent activity was not recorded"),
            Err(e) => tracing::warn!(%e, "agent activity was not recorded"),
        }
    }

    /// Agent statistics for the last `days` days (see [`crate::agents::stats`]).
    pub async fn agent_stats(&self, days: u32, project: Option<String>, within_min: u64) -> Result<crate::agents::AgentStats, StoreError> {
        let store = self.inner.store.clone();
        let since = Utc::now() - chrono::Duration::days(i64::from(days.max(1)));
        // Names folded into a project (wp-admin into its site) count as that project.
        let catalog = self.catalog_within(FOLD_TTL).await?;
        let project = project.map(|p| catalog.canonical(&p).to_owned());
        tokio::task::spawn_blocking(move || {
            let mut act = store.activity_since(since)?;
            let mut fails = store.failures_since(since)?;
            for a in &mut act {
                if let Some(p) = a.project.as_mut() {
                    *p = catalog.canonical(p).to_owned();
                }
            }
            for f in &mut fails {
                f.project = catalog.canonical(&f.project).to_owned();
            }
            Ok(crate::agents::stats(&act, &fails, Some(since), within_min, project.as_deref()))
        })
        .await
        .map_err(|e| StoreError::Backend(e.to_string()))?
    }

    /// Coding-agent sessions of the last `days` days (of `project`, or all), newest first, each
    /// with the events it was shown (newest first, at most `per` of them, and how many in all).
    pub async fn agent_sessions(&self, days: u32, project: Option<String>, limit: usize, per: usize) -> Result<Vec<crate::agents::SessionSummary>, StoreError> {
        let since = Utc::now() - chrono::Duration::days(i64::from(days.max(1)));
        let runs = self.runs_of(project, Some(true), limit).await?;
        let store = self.inner.store.clone();
        tokio::task::spawn_blocking(move || {
            let reads = store.session_reads(since)?;
            let mut out = Vec::new();
            for r in runs.into_iter().filter(|r| r.last >= since.to_rfc3339_opts(chrono::SecondsFormat::Micros, true)) {
                let mut ids: Vec<&str> = Vec::new();
                for (agent, session, id) in reads.iter().rev() {
                    if r.run.strip_prefix(agent.as_str()).and_then(|x| x.strip_prefix(':')) == Some(session.as_str()) && !ids.contains(&id.as_str()) {
                        ids.push(id);
                    }
                }
                let mut read = Vec::new();
                for id in ids.iter().take(per) {
                    if let Some(e) = store.get(id)? {
                        read.push(crate::agents::ReadEvent { id: e.id.clone(), run: e.run.clone(), project: e.project.clone(), kind: e.kind.clone(), title: crate::grouping::title(&e), failure: crate::grouping::is_failure(&e) });
                    }
                }
                out.push(crate::agents::SessionSummary { read_count: ids.len() as u64, read, run: r });
            }
            Ok(out)
        })
        .await
        .map_err(|e| StoreError::Backend(e.to_string()))?
    }

    /// Which events of `run` agents saw.
    pub async fn reads_in_run(&self, run: String) -> Result<Vec<crate::agents::EventRead>, StoreError> {
        let store = self.inner.store.clone();
        tokio::task::spawn_blocking(move || store.reads_in_run(&run))
            .await
            .map_err(|e| StoreError::Backend(e.to_string()))?
    }

    /// Runs a synchronous store call on a blocking thread.
    async fn blocking<T: Send + 'static>(&self, f: impl FnOnce(&dyn Store) -> Result<T, StoreError> + Send + 'static) -> Result<T, StoreError> {
        let store = self.inner.store.clone();
        tokio::task::spawn_blocking(move || f(store.as_ref()))
            .await
            .map_err(|e| StoreError::Backend(e.to_string()))?
    }

    /// Saves `ids` (llm.call events) as cases of `dataset`. Returns the new cases' count and,
    /// per id that could not be saved, why.
    pub async fn eval_add(
        &self,
        dataset: String,
        ids: Vec<String>,
        label: crate::evals::Label,
        note: Option<String>,
    ) -> Result<(usize, Vec<String>), StoreError> {
        if !crate::evals::valid_dataset(&dataset) {
            return Ok((0, vec![format!("invalid dataset name `{dataset}` (letters, digits, - _ . only)")]));
        }
        self.blocking(move |s| {
            let mut cases = Vec::new();
            let mut skipped = Vec::new();
            for id in &ids {
                match s.get(id)? {
                    None => skipped.push(format!("{id}: no such event")),
                    Some(e) => match crate::evals::EvalCase::from_call(&e, &dataset, label, note.clone()) {
                        Ok(c) => cases.push(c),
                        Err(why) => skipped.push(why),
                    },
                }
            }
            let added = if cases.is_empty() { 0 } else { s.eval_add(&cases)? };
            if added < cases.len() {
                skipped.push(format!("{} already in {dataset}", cases.len() - added));
            }
            Ok((added, skipped))
        })
        .await
    }

    pub async fn eval_list(&self, dataset: String, project: Option<String>) -> Result<Vec<crate::evals::EvalCase>, StoreError> {
        self.blocking(move |s| s.eval_list(&dataset, project.as_deref())).await
    }

    pub async fn eval_datasets(&self, project: Option<String>) -> Result<Vec<crate::evals::DatasetSummary>, StoreError> {
        self.blocking(move |s| s.eval_datasets(project.as_deref())).await
    }

    pub async fn eval_remove(&self, dataset: String, ids: Vec<String>) -> Result<usize, StoreError> {
        self.blocking(move |s| s.eval_remove(&dataset, &ids)).await
    }

    /// A test command passed: the failures its processes recorded become expected in it
    /// ([`crate::TestRun`]) and leave the status line and Problems. Returns how many.
    pub async fn passed_test(&self, t: crate::TestRun) -> Result<u64, StoreError> {
        let projects = self.members(&t.project).await?;
        let n = self.blocking(move |s| s.mark_test_run(&t, &projects)).await?;
        if n > 0 {
            self.forget_catalog();
        }
        Ok(n)
    }

    /// Passing test runs with failures inside (of `project`, or all), newest first.
    pub async fn test_runs(&self, project: Option<String>, mut f: crate::TestRunFilter) -> Result<Vec<crate::TestRun>, StoreError> {
        if let Some(p) = project {
            f.projects = self.members(&p).await?;
        }
        self.blocking(move |s| s.test_runs(&f)).await
    }

    /// Live events, after they are stored.
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Envelope>> {
        self.inner.bus.subscribe()
    }

    pub async fn query(&self, mut q: Query) -> Result<Vec<Envelope>, StoreError> {
        if let Some(p) = q.project.clone()
            && q.also.is_empty()
        {
            q.also = self.members(&p).await?.into_iter().filter(|m| *m != p).collect();
        }
        let store = self.inner.store.clone();
        tokio::task::spawn_blocking(move || store.query(&q))
            .await
            .map_err(|e| StoreError::Backend(e.to_string()))?
    }

    pub async fn get(&self, id: String) -> Result<Option<Envelope>, StoreError> {
        let store = self.inner.store.clone();
        tokio::task::spawn_blocking(move || store.get(&id))
            .await
            .map_err(|e| StoreError::Backend(e.to_string()))?
    }
}

async fn write_loop(
    store: Arc<dyn Store>,
    mut rx: mpsc::Receiver<Job>,
    bus: broadcast::Sender<Arc<Envelope>>,
    cfg: HubConfig,
) {
    while let Some(first) = rx.recv().await {
        let mut count = first.events.len();
        let mut jobs = vec![first];
        let deadline = Instant::now() + cfg.batch_window;
        while count < cfg.batch_max {
            match timeout_at(deadline, rx.recv()).await {
                Ok(Some(job)) => {
                    count += job.events.len();
                    jobs.push(job);
                }
                Ok(None) | Err(_) => break,
            }
        }
        let (events, waiters): (Vec<Vec<Envelope>>, Vec<_>) = jobs.into_iter().map(|j| (j.events, j.done)).unzip();
        let batch: Vec<Envelope> = events.into_iter().flatten().collect();
        let s = store.clone();
        let result = tokio::task::spawn_blocking(move || {
            let mut batch = batch;
            for e in &mut batch {
                fit(e, MAX_STORED_EVENT_BYTES);
            }
            s.insert(&batch).map(|stored| batch.into_iter().zip(stored).filter_map(|(e, new)| new.then_some(e)).collect::<Vec<_>>())
        })
            .await
            .unwrap_or_else(|e| Err(StoreError::Backend(format!("store writer panicked: {e}"))));
        match result {
            Ok(batch) => {
                for w in waiters {
                    let _ = w.send(Ok(()));
                }
                // Only events stored now: a client retry was already streamed the first time.
                for e in batch {
                    // No subscribers is fine: nobody is watching live.
                    let _ = bus.send(Arc::new(e));
                }
            }
            Err(err) => {
                tracing::error!(%err, "a batch of events could not be stored");
                let msg = err.to_string();
                for w in waiters {
                    let _ = w.send(Err(msg.clone()));
                }
            }
        }
    }
}

/// Most bytes one event takes in the store (its JSON). The native API refuses larger envelopes;
/// other adapters (OTLP, agent hooks) can produce them, and they are cut down here.
pub const MAX_STORED_EVENT_BYTES: usize = glint_protocol::MAX_ENVELOPE_BYTES;

/// A cheap lower bound of a value's JSON size, so most events skip serialising twice.
fn rough_size(v: &Value) -> usize {
    match v {
        Value::String(s) => s.len() + 2,
        Value::Array(a) => a.iter().map(rough_size).sum::<usize>() + a.len() + 1,
        Value::Object(m) => m.iter().map(|(k, v)| k.len() + 3 + rough_size(v)).sum::<usize>() + 1,
        _ => 4,
    }
}

/// Cuts every string in `v` longer than `max` bytes, saying how much went.
fn cut_strings(v: &mut Value, max: usize) {
    match v {
        Value::String(s) if s.len() > max => {
            let mut end = max;
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            let gone = s.len() - end;
            s.truncate(end);
            s.push_str(&format!("…[truncated {gone} bytes]"));
        }
        Value::Array(a) => a.iter_mut().for_each(|x| cut_strings(x, max)),
        Value::Object(m) => m.values_mut().for_each(|x| cut_strings(x, max)),
        _ => {}
    }
}

/// Makes an event fit in `max` bytes of JSON: cuts its longest strings, and when that is not
/// enough (a huge array of small values), keeps the start of the payload as a preview. Sets
/// `meta.truncated` to the original size. Returns whether it changed anything.
pub fn fit(e: &mut Envelope, max: usize) -> bool {
    let rough = rough_size(&e.payload) + e.meta.extra.iter().map(|(k, v)| k.len() + rough_size(v)).sum::<usize>();
    // JSON escaping can at most sextuple a string (`\u0001`), so anything under max/6 fits.
    if rough < max / 6 {
        return false;
    }
    let size = |e: &Envelope| serde_json::to_vec(e).map_or(usize::MAX, |b| b.len());
    let original = size(e);
    if original <= max {
        return false;
    }
    let mut cut = max / 4;
    while cut >= 64 {
        cut_strings(&mut e.payload, cut);
        for v in e.meta.extra.values_mut() {
            cut_strings(v, cut);
        }
        if size(e) <= max {
            e.meta.extra.insert("truncated".into(), json!(original));
            return true;
        }
        cut /= 4;
    }
    let text = serde_json::to_string(&e.payload).unwrap_or_default();
    let mut end = text.len().min(4096);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    e.payload = json!({ "$truncated": true, "bytes": original, "preview": &text[..end] });
    e.meta.extra.retain(|_, v| rough_size(v) < 1024);
    e.meta.extra.insert("truncated".into(), json!(original));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_protocol::{BodyFormat, parse_body};

    #[derive(Default)]
    struct MemStore(Mutex<Vec<Envelope>>);

    #[tokio::test]
    async fn system_tool_crashes_are_left_out_unless_asked_for() {
        let store = Arc::new(MemStore::default());
        let (hub, _writer) = Hub::start(store.clone(), HubConfig::default());
        let crash = |run: &str| {
            let j = format!(r#"{{"kind":"core.exception","run":"{run}","payload":{{"class":"E","frames":[{{"file":"/opt/homebrew/Library/Homebrew/x.py"}}]}}}}"#);
            hub.normalise(parse_body(j.as_bytes(), BodyFormat::Json).unwrap().into_iter().map(Result::unwrap).collect())
        };
        hub.submit(crash("a")).await.unwrap();
        assert!(store.0.lock().unwrap().is_empty());
        hub.set_system_crashes(true);
        hub.submit(crash("b")).await.unwrap();
        assert_eq!(store.0.lock().unwrap().iter().map(|e| e.run.as_str()).collect::<Vec<_>>(), ["b"]);
    }

    /// A client that retries a batch (its first POST timed out after glintd stored it) must not
    /// show up twice to live viewers and waiters.
    #[tokio::test]
    async fn a_retried_event_is_streamed_once() {
        let store = Arc::new(MemStore::default());
        let (hub, _writer) = Hub::start(store.clone(), HubConfig::default());
        let mut live = hub.subscribe();
        let ev = || hub.normalise(parse_body(br#"{"id":"01RETRY","kind":"core.value","payload":1}"#, BodyFormat::Json).unwrap().into_iter().map(Result::unwrap).collect());
        hub.submit(ev()).await.unwrap();
        hub.submit(ev()).await.unwrap();
        hub.submit(hub.normalise(parse_body(br#"{"id":"01OTHER","kind":"core.value","payload":2}"#, BodyFormat::Json).unwrap().into_iter().map(Result::unwrap).collect())).await.unwrap();
        assert_eq!(live.recv().await.unwrap().id, "01RETRY");
        assert_eq!(live.recv().await.unwrap().id, "01OTHER");
        assert_eq!(store.0.lock().unwrap().len(), 2);
    }

    impl Store for MemStore {
        fn insert(&self, events: &[Envelope]) -> Result<Vec<bool>, StoreError> {
            let mut all = self.0.lock().unwrap();
            let mut stored = Vec::with_capacity(events.len());
            for e in events {
                let new = !all.iter().any(|x| x.id == e.id);
                if new {
                    all.push(e.clone());
                }
                stored.push(new);
            }
            Ok(stored)
        }
        fn query(&self, q: &Query) -> Result<Vec<Envelope>, StoreError> {
            Ok(self.0.lock().unwrap().iter().filter(|e| q.matches(e)).cloned().collect())
        }
        fn get(&self, id: &str) -> Result<Option<Envelope>, StoreError> {
            Ok(self.0.lock().unwrap().iter().find(|e| e.id == id).cloned())
        }
        fn runs(&self, _: &RunFilter) -> Result<Vec<RunSummary>, StoreError> {
            Ok(vec![])
        }
    }

    #[tokio::test]
    async fn pauses_register_on_store_and_resume_records_an_event() {
        let (hub, _w) = Hub::start(Arc::new(MemStore::default()), HubConfig::default());
        let inc = parse_body(br#"{"id":"p1","kind":"ctl.pause","payload":{"reason":"check"},"run":"r1"}"#, BodyFormat::Json)
            .unwrap()
            .into_iter()
            .map(Result::unwrap)
            .collect();
        let events = hub.normalise(inc);
        hub.submit(events).await.unwrap();
        assert_eq!(hub.control().pending()[0].reason.as_deref(), Some("check"));
        hub.resume("p1", Resolution::Continue { value: Some(json!(3)) }, "test").await.unwrap();
        assert!(hub.control().pending().is_empty());
        let all = hub.query(Query::default()).await.unwrap();
        let resume = all.iter().find(|e| e.kind == "ctl.resume").unwrap();
        assert_eq!(resume.payload, json!({"action": "continue", "value": 3, "target": "p1", "by": "test"}));
        assert_eq!(resume.run, "r1");
    }

    #[tokio::test]
    async fn events_are_stored_before_they_are_published() {
        let store = Arc::new(MemStore::default());
        let (hub, _w) = Hub::start(store.clone(), HubConfig::default());
        let mut sub = hub.subscribe();
        let inc = parse_body(br#"[{"kind":"core.value","payload":1},{"kind":"core.value","payload":2}]"#, BodyFormat::Json)
            .unwrap()
            .into_iter()
            .map(Result::unwrap)
            .collect();
        let events = hub.normalise(inc);
        hub.submit(events).await.unwrap();
        // Read-your-writes: stored before submit returns.
        assert_eq!(hub.query(Query::default()).await.unwrap().len(), 2);
        let first = sub.recv().await.unwrap();
        assert_eq!(first.payload, 1);
        assert!(hub.get(first.id.clone()).await.unwrap().is_some());
        assert_eq!(sub.recv().await.unwrap().payload, 2);
        assert_eq!(hub.query(Query::default()).await.unwrap().len(), 2);
    }

    /// Holds every write until the test lets go.
    struct GatedStore(Arc<Mutex<()>>, MemStore);

    impl Store for GatedStore {
        fn insert(&self, events: &[Envelope]) -> Result<Vec<bool>, StoreError> {
            let _open = self.0.lock().unwrap();
            self.1.insert(events)
        }
        fn query(&self, q: &Query) -> Result<Vec<Envelope>, StoreError> {
            self.1.query(q)
        }
        fn get(&self, id: &str) -> Result<Option<Envelope>, StoreError> {
            self.1.get(id)
        }
        fn runs(&self, f: &RunFilter) -> Result<Vec<RunSummary>, StoreError> {
            self.1.runs(f)
        }
    }

    fn one(hub: &Hub, n: i64) -> Vec<Envelope> {
        let inc = parse_body(format!(r#"{{"kind":"core.value","payload":{n}}}"#).as_bytes(), BodyFormat::Json).unwrap().into_iter().map(Result::unwrap).collect();
        hub.normalise(inc)
    }

    #[tokio::test(flavor = "multi_thread")]
    #[allow(clippy::await_holding_lock)] // the held gate is the point: it stalls the writer thread
    async fn a_full_queue_answers_busy_instead_of_waiting() {
        let gate = Arc::new(Mutex::new(()));
        let held = gate.lock().unwrap();
        let cfg = HubConfig { queue: 1, batch_max: 1, ..HubConfig::default() };
        let (hub, _w) = Hub::start(Arc::new(GatedStore(gate.clone(), MemStore::default())), cfg);
        // The writer takes the first job and waits on the gate; the second fills the queue.
        let first = tokio::spawn({
            let (h, e) = (hub.clone(), one(&hub, 1));
            async move { h.submit(e).await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let second = tokio::spawn({
            let (h, e) = (hub.clone(), one(&hub, 2));
            async move { h.submit(e).await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(matches!(hub.submit(one(&hub, 3)).await, Err(SubmitError::Busy)));
        drop(held);
        first.await.unwrap().unwrap();
        second.await.unwrap().unwrap();
        assert_eq!(hub.query(Query::default()).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn oversized_events_are_cut_before_they_are_stored() {
        let store = Arc::new(MemStore::default());
        let (hub, _w) = Hub::start(store.clone(), HubConfig::default());
        let big = "x".repeat(3 * MAX_STORED_EVENT_BYTES);
        let mut events = one(&hub, 0);
        events[0].payload = json!({ "prompt": big, "small": "kept" });
        hub.submit(events).await.unwrap();
        let got = hub.query(Query::default()).await.unwrap().remove(0);
        assert!(serde_json::to_vec(&got).unwrap().len() <= MAX_STORED_EVENT_BYTES);
        assert_eq!(got.payload["small"], "kept");
        let prompt = got.payload["prompt"].as_str().unwrap();
        assert!(prompt.starts_with("xxxx") && prompt.contains("…[truncated "), "{}", &prompt[prompt.len() - 40..]);
        assert!(got.meta.extra["truncated"].as_u64().unwrap() > 3 * MAX_STORED_EVENT_BYTES as u64);
    }

    #[test]
    fn fit_falls_back_to_a_preview_and_leaves_small_events_alone() {
        let hub_less = |payload: Value| Envelope { payload, ..serde_json::from_value(json!({"v":1,"id":"a","ts":"2026-01-01T00:00:00Z","run":"r","project":"p","kind":"core.json","payload":null})).unwrap() };
        let mut small = hub_less(json!({"a": "b"}));
        assert!(!fit(&mut small, 1000));
        assert!(small.meta.extra.get("truncated").is_none());
        // Many small numbers: cutting strings cannot help.
        let mut many = hub_less(json!((0..5000).collect::<Vec<_>>()));
        assert!(fit(&mut many, 4000));
        assert_eq!(many.payload["$truncated"], true);
        assert!(serde_json::to_vec(&many).unwrap().len() <= 4000 + 4096);
        // Multi-byte text is cut on a character boundary.
        let mut text = hub_less(json!("é".repeat(5000)));
        assert!(fit(&mut text, 4000));
        assert!(text.payload.as_str().unwrap().contains("…[truncated "));
    }
}
