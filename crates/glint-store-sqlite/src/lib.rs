//! SQLite implementation of [`glint_core::Store`]: one file, WAL mode, FTS5 over the string
//! values of each event.
//!
//! Each envelope is stored whole as JSON (`body`) plus the columns filters need. Rows are
//! ordered by `seq`, the insertion order, which is what "oldest first" means everywhere.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, SecondsFormat, Utc};
use glint_core::agents::{Activity, EventRead, Failure};
use glint_core::evals::{DatasetSummary, EvalCase, Label};
use glint_core::grouping::{self, ProjectPrefs};
use glint_core::{Problem, ProblemFilter, Query, RunFilter, RunSummary, Store, StoreError, TestFailure, TestRun, TestRunFilter};
use glint_protocol::Envelope;
use rusqlite::{Connection, OpenFlags, params_from_iter, types::Value as Sql};
use serde_json::Value;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS events (
    seq     INTEGER PRIMARY KEY,
    id      TEXT    NOT NULL UNIQUE,
    ts      TEXT    NOT NULL,
    run     TEXT    NOT NULL,
    project TEXT    NOT NULL,
    kind    TEXT    NOT NULL,
    level   INTEGER NOT NULL,
    parent  TEXT,
    body    TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS events_project ON events (project, seq);
CREATE INDEX IF NOT EXISTS events_run     ON events (run, seq);
CREATE INDEX IF NOT EXISTS events_kind    ON events (kind, seq);
CREATE VIRTUAL TABLE IF NOT EXISTS events_fts
    USING fts5 (text, content = '', contentless_delete = 1, tokenize = 'unicode61');

-- What coding agents did with Glint (glint_core::agents). Pruned with the events.
CREATE TABLE IF NOT EXISTS agent_activity (
    seq          INTEGER PRIMARY KEY,
    ts           TEXT    NOT NULL,
    agent        TEXT    NOT NULL,
    session      TEXT,
    project      TEXT,
    action       TEXT    NOT NULL,
    tool         TEXT,
    duration_ms  INTEGER,
    result_bytes INTEGER,
    is_error     INTEGER NOT NULL DEFAULT 0,
    error_events INTEGER NOT NULL DEFAULT 0,
    detail       TEXT
);
CREATE INDEX IF NOT EXISTS agent_activity_ts ON agent_activity (ts);
-- The events each activity put in front of the agent.
CREATE TABLE IF NOT EXISTS agent_reads (
    activity INTEGER NOT NULL,
    event_id TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS agent_reads_event    ON agent_reads (event_id);
CREATE INDEX IF NOT EXISTS agent_reads_activity ON agent_reads (activity);

-- Eval datasets (glint_core::evals): copies of llm.call inputs, kept until removed (not pruned).
CREATE TABLE IF NOT EXISTS eval_cases (
    seq          INTEGER PRIMARY KEY,
    id           TEXT    NOT NULL UNIQUE,
    dataset      TEXT    NOT NULL,
    project      TEXT    NOT NULL,
    source_event TEXT    NOT NULL,
    created      TEXT    NOT NULL,
    label        TEXT    NOT NULL,
    note         TEXT,
    input        TEXT    NOT NULL,
    reference    TEXT,
    UNIQUE (dataset, source_event)
);
CREATE INDEX IF NOT EXISTS eval_cases_dataset ON eval_cases (dataset, seq);
"#;

/// A program failure ([`glint_core::grouping::is_failure`]): it has a problem signature.
const FAILURE: &str = "e.sig IS NOT NULL";

/// Schema version 1: `events.agent` (the event came from a coding agent), `events.sig` (a
/// program failure's problem signature, `glint_core::grouping::signature`) and the project
/// menu's choices. Existing rows are filled in from their stored bodies; nothing is removed.
fn migrate(c: &Connection) -> rusqlite::Result<()> {
    let version: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < 1 {
        migrate_v1(c)?;
    }
    if version < 2 {
        migrate_v2(c)?;
    }
    if version < 3 {
        migrate_v3(c)?;
    }
    if version < 4 {
        migrate_v4(c)?;
    }
    Ok(())
}

/// Schema version 4: `project_prefs.runner`, the test runner chosen for a project (empty: Glint
/// decides). Nothing existing changes.
fn migrate_v4(c: &Connection) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    let cols: Vec<String> = tx.prepare("PRAGMA table_info(project_prefs)")?.query_map([], |r| r.get(1))?.collect::<Result<_, _>>()?;
    if !cols.iter().any(|c| c == "runner") {
        tx.execute_batch("ALTER TABLE project_prefs ADD COLUMN runner TEXT")?;
    }
    tx.execute_batch("PRAGMA user_version = 4;")?;
    tx.commit()
}

/// Schema version 3: failures expected in a passing test run. `events.expected` holds the test
/// run's id (also in the body as `meta.expected`); `test_runs` keeps the test commands that passed
/// (`glint_core::TestRun`). Nothing existing changes.
fn migrate_v3(c: &Connection) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    let cols: Vec<String> = tx.prepare("PRAGMA table_info(events)")?.query_map([], |r| r.get(1))?.collect::<Result<_, _>>()?;
    if !cols.iter().any(|c| c == "expected") {
        tx.execute_batch("ALTER TABLE events ADD COLUMN expected TEXT")?;
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS events_expected ON events (expected) WHERE expected IS NOT NULL;
         CREATE TABLE IF NOT EXISTS test_runs (
             id      TEXT PRIMARY KEY,
             project TEXT NOT NULL,
             command TEXT NOT NULL,
             cwd     TEXT,
             started TEXT NOT NULL,
             ended   TEXT NOT NULL,
             source  TEXT NOT NULL,
             session TEXT
         );
         CREATE INDEX IF NOT EXISTS test_runs_project ON test_runs (project, ended);
         PRAGMA user_version = 3;",
    )?;
    tx.commit()
}

/// Schema version 2: events from inline code (a heredoc, `python -c`, `node -e`, `php -r`) that
/// were filed under the repository they ran in move to [`grouping::INLINE_PROJECT`], as new ones
/// do (see the normaliser), so they stop being that repository's problems. Agents' events stay.
fn migrate_v2(c: &Connection) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    let rows: Vec<(i64, String)> = tx
        .prepare(
            "SELECT seq, json_extract(body, '$.origin.file') AS f FROM events
             WHERE agent = 0 AND project <> ?1 AND f IS NOT NULL
               AND (f LIKE '%>' OR f LIKE '%]' OR f LIKE '%]-wrapper' OR f LIKE '%code' OR f = '-' OR f LIKE '%/-')",
        )?
        .query_map([grouping::INLINE_PROJECT], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    {
        let mut set = tx.prepare("UPDATE events SET project = ?1, body = json_set(body, '$.project', ?1) WHERE seq = ?2")?;
        for (seq, file) in rows {
            if grouping::is_inline_code(&file) {
                set.execute(rusqlite::params![grouping::INLINE_PROJECT, seq])?;
            }
        }
    }
    tx.execute_batch("PRAGMA user_version = 2;")?;
    tx.commit()
}

fn migrate_v1(c: &Connection) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    let cols: Vec<String> = tx.prepare("PRAGMA table_info(events)")?.query_map([], |r| r.get(1))?.collect::<Result<_, _>>()?;
    if !cols.iter().any(|c| c == "agent") {
        tx.execute_batch("ALTER TABLE events ADD COLUMN agent INTEGER NOT NULL DEFAULT 0")?;
    }
    if !cols.iter().any(|c| c == "sig") {
        tx.execute_batch("ALTER TABLE events ADD COLUMN sig TEXT")?;
    }
    tx.execute_batch("UPDATE events SET agent = 1 WHERE json_extract(body, '$.origin.lang') = 'agent'")?;
    let failed: Vec<(i64, String)> = tx
        .prepare("SELECT seq, body FROM events WHERE level >= 4 AND agent = 0 AND sig IS NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    {
        let mut set = tx.prepare("UPDATE events SET sig = ?1 WHERE seq = ?2")?;
        for (seq, body) in failed {
            if let Ok(e) = serde_json::from_str::<Envelope>(&body)
                && grouping::is_failure(&e)
            {
                set.execute(rusqlite::params![grouping::signature(&e), seq])?;
            }
        }
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS events_sig ON events (project, sig) WHERE sig IS NOT NULL;
         CREATE TABLE IF NOT EXISTS project_prefs (
             project TEXT PRIMARY KEY,
             pinned  INTEGER NOT NULL DEFAULT 0,
             hidden  INTEGER NOT NULL DEFAULT 0
         );
         PRAGMA user_version = 1;",
    )?;
    tx.commit()
}

/// ` AND project IN (?, ?)` for a non-empty list.
fn in_projects(col: &str, projects: &[String], args: &mut Vec<Sql>) -> String {
    if projects.is_empty() {
        return String::new();
    }
    args.extend(projects.iter().map(|p| Sql::Text(p.clone())));
    format!(" AND {col} IN ({})", vec!["?"; projects.len()].join(", "))
}

/// Most text indexed per event. Each distinct key and string is indexed once, so a big value of
/// repeated records (a 1 MB export of 2,000 orders) fits with every distinct value in it.
const FTS_TEXT_MAX: usize = 256 * 1024;

pub struct SqliteStore {
    writer: Mutex<Connection>,
    /// A second connection so reads never wait for a write transaction. Absent in memory,
    /// where connections cannot share a database.
    reader: Option<Mutex<Connection>>,
}

impl SqliteStore {
    /// Opens (or creates) the database at `path`. A file that is not a SQLite database, or one
    /// SQLite reports as damaged, gives [`StoreError::Corrupt`].
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        Self::open_inner(path.as_ref()).map_err(|e| match e {
            rusqlite::Error::SqliteFailure(f, msg)
                if matches!(f.code, rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt) =>
            {
                StoreError::Corrupt(msg.unwrap_or_else(|| f.to_string()))
            }
            other => backend(other),
        })
    }

    /// [`open`](Self::open), and when the file is corrupt: move it (and its `-wal` / `-shm`
    /// files) aside as `<name>.corrupt-<unix seconds>` and start with an empty database. Returns
    /// where the damaged file went, so the caller can say so. A daemon that cannot open its
    /// store would otherwise fail at every start, and a login service would restart it forever.
    pub fn open_or_recover(path: impl AsRef<Path>) -> Result<(Self, Option<PathBuf>), StoreError> {
        let path = path.as_ref();
        match Self::open(path) {
            Err(StoreError::Corrupt(_)) => {
                let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "glint.db".into());
                let aside = path.with_file_name(format!("{name}.corrupt-{ts}"));
                std::fs::rename(path, &aside).map_err(|e| StoreError::Backend(format!("moving {} aside: {e}", path.display())))?;
                for ext in ["-wal", "-shm"] {
                    let side = path.with_file_name(format!("{name}{ext}"));
                    if side.exists() {
                        let _ = std::fs::rename(&side, aside.with_file_name(format!("{name}.corrupt-{ts}{ext}")));
                    }
                }
                Ok((Self::open(path)?, Some(aside)))
            }
            other => other.map(|s| (s, None)),
        }
    }

    fn open_inner(path: &Path) -> Result<Self, rusqlite::Error> {
        let writer = Connection::open(path)?;
        // Incremental auto-vacuum lets pruning give space back to the disk. It must be set before
        // the first table exists; a database created without it is converted once (a VACUUM).
        let vacuum_mode: i64 = writer.query_row("PRAGMA auto_vacuum", [], |r| r.get(0))?;
        if vacuum_mode != 2 {
            writer.execute_batch("PRAGMA auto_vacuum = INCREMENTAL; VACUUM;")?;
        }
        writer.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000;")?;
        writer.execute_batch(SCHEMA)?;
        migrate(&writer)?;
        let reader = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        reader.execute_batch("PRAGMA busy_timeout = 5000;")?;
        Ok(Self {
            writer: Mutex::new(writer),
            reader: Some(Mutex::new(reader)),
        })
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory().map_err(backend)?;
        conn.execute_batch(SCHEMA).map_err(backend)?;
        migrate(&conn).map_err(backend)?;
        Ok(Self {
            writer: Mutex::new(conn),
            reader: None,
        })
    }

    /// Deletes the oldest events so that none is older than `keep_days` and at most `max_events`
    /// remain, with their search-index rows, in batches (writers are never held up for long).
    /// Then gives the space back to the disk. Returns how many events were removed.
    pub fn prune(&self, keep_days: Option<u32>, max_events: Option<u64>) -> Result<u64, StoreError> {
        let mut boundary: i64 = 0; // events with seq <= boundary go
        {
            let conn = self.writer.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(days) = keep_days.filter(|d| *d > 0) {
                let cutoff = (chrono::Utc::now() - chrono::Duration::days(i64::from(days))).to_rfc3339_opts(SecondsFormat::Micros, true);
                // ts is close to insertion order; the newest old-enough event bounds the cut.
                let b: Option<i64> = conn
                    .query_row("SELECT max(seq) FROM events WHERE ts < ?1", [&cutoff], |r| r.get(0))
                    .map_err(backend)?;
                boundary = boundary.max(b.unwrap_or(0));
            }
            if let Some(max) = max_events.filter(|m| *m > 0) {
                let b: Option<i64> = conn
                    .query_row("SELECT seq FROM events ORDER BY seq DESC LIMIT 1 OFFSET ?1", [i64::try_from(max).unwrap_or(i64::MAX)], |r| r.get(0))
                    .ok();
                boundary = boundary.max(b.unwrap_or(0));
            }
        }
        if boundary == 0 {
            return Ok(0);
        }
        self.delete_upto(boundary)
    }

    /// Bytes the database holds in use: its pages minus the free ones.
    pub fn used_bytes(&self) -> Result<u64, StoreError> {
        let conn = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        let pages: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0)).map_err(backend)?;
        let free: i64 = conn.query_row("PRAGMA freelist_count", [], |r| r.get(0)).map_err(backend)?;
        let size: i64 = conn.query_row("PRAGMA page_size", [], |r| r.get(0)).map_err(backend)?;
        Ok(u64::try_from((pages - free) * size).unwrap_or(0))
    }

    /// Deletes the oldest events until the database holds at most `max_bytes` (0: no cap). It
    /// goes down to 90% of the cap, so a busy program does not set it off after every write.
    /// Returns how many events were removed.
    pub fn prune_bytes(&self, max_bytes: u64) -> Result<u64, StoreError> {
        if max_bytes == 0 {
            return Ok(0);
        }
        let target = max_bytes - max_bytes / 10;
        let mut removed = 0;
        // Each round removes the share of events the excess suggests; the index and free pages
        // make that a guess, so a few rounds close in on the target.
        for _ in 0..8 {
            let used = self.used_bytes()?;
            if (used <= max_bytes && removed == 0) || used <= target {
                break;
            }
            let boundary: Option<i64> = {
                let conn = self.writer.lock().unwrap_or_else(|p| p.into_inner());
                let n: i64 = conn.query_row("SELECT count(*) FROM events", [], |r| r.get(0)).map_err(backend)?;
                if n == 0 {
                    break;
                }
                #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
                let k = ((n as f64) * (used - target) as f64 / used as f64).ceil() as i64;
                conn.query_row("SELECT seq FROM events ORDER BY seq LIMIT 1 OFFSET ?1", [k.clamp(1, n) - 1], |r| r.get(0)).ok()
            };
            let Some(b) = boundary else { break };
            removed += self.delete_upto(b)?;
        }
        Ok(removed)
    }

    /// Deletes every event.
    pub fn clear(&self) -> Result<u64, StoreError> {
        self.delete_upto(i64::MAX)
    }

    fn delete_upto(&self, boundary: i64) -> Result<u64, StoreError> {
        self.delete_where("seq <= ?", &[Sql::Integer(boundary)])
    }

    /// Deletes the events matching `cond` with their search-index rows, 2,000 per transaction.
    fn delete_where(&self, cond: &str, args: &[Sql]) -> Result<u64, StoreError> {
        let select = format!("SELECT seq FROM events WHERE {cond} ORDER BY seq LIMIT 2000");
        let mut removed = 0u64;
        loop {
            let conn = self.writer.lock().unwrap_or_else(|p| p.into_inner());
            let tx = conn.unchecked_transaction().map_err(backend)?;
            let ids: Vec<i64> = {
                let mut st = tx.prepare_cached(&select).map_err(backend)?;
                st.query_map(params_from_iter(args.iter().cloned()), |r| r.get(0)).map_err(backend)?.collect::<Result<_, _>>().map_err(backend)?
            };
            if ids.is_empty() {
                break;
            }
            {
                let mut fts = tx.prepare_cached("DELETE FROM events_fts WHERE rowid = ?1").map_err(backend)?;
                let mut ev = tx.prepare_cached("DELETE FROM events WHERE seq = ?1").map_err(backend)?;
                for id in &ids {
                    fts.execute([id]).map_err(backend)?;
                    ev.execute([id]).map_err(backend)?;
                }
            }
            tx.commit().map_err(backend)?;
            removed += ids.len() as u64;
        }
        let conn = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        // Agent activity never outlives the events it is about.
        if removed > 0 {
            conn.execute_batch(
                "DELETE FROM agent_reads WHERE activity IN (SELECT seq FROM agent_activity
                     WHERE ts < COALESCE((SELECT min(ts) FROM events), '9999'));
                 DELETE FROM agent_activity WHERE ts < COALESCE((SELECT min(ts) FROM events), '9999');
                 DELETE FROM test_runs WHERE ended < COALESCE((SELECT min(ts) FROM events), '9999');",
            )
            .map_err(backend)?;
        }
        // incremental_vacuum frees one page per step: it must be stepped to the end.
        {
            let mut st = conn.prepare("PRAGMA incremental_vacuum").map_err(backend)?;
            let mut rows = st.query([]).map_err(backend)?;
            while rows.next().map_err(backend)?.is_some() {}
        }
        let mut st = conn.prepare("PRAGMA wal_checkpoint(TRUNCATE)").map_err(backend)?;
        let mut rows = st.query([]).map_err(backend)?;
        while rows.next().map_err(backend)?.is_some() {}
        Ok(removed)
    }

    /// How many events are stored, and how big the database file is.
    pub fn stats(&self) -> Result<(u64, u64), StoreError> {
        self.read(|c| {
            let n: i64 = c.query_row("SELECT count(*) FROM events", [], |r| r.get(0)).map_err(backend)?;
            let pages: i64 = c.query_row("PRAGMA page_count", [], |r| r.get(0)).map_err(backend)?;
            let size: i64 = c.query_row("PRAGMA page_size", [], |r| r.get(0)).map_err(backend)?;
            Ok((u64::try_from(n).unwrap_or(0), u64::try_from(pages * size).unwrap_or(0)))
        })
    }

    fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T, StoreError>) -> Result<T, StoreError> {
        let m = self.reader.as_ref().unwrap_or(&self.writer);
        let conn = m.lock().unwrap_or_else(|p| p.into_inner());
        f(&conn)
    }
}

impl Store for SqliteStore {
    fn insert(&self, events: &[Envelope]) -> Result<Vec<bool>, StoreError> {
        let mut conn = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        let tx = conn.transaction().map_err(backend)?;
        let mut stored = Vec::with_capacity(events.len());
        {
            // A repeated id is a client retry: the first copy wins.
            let mut ins = tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO events (id, ts, run, project, kind, level, parent, body, agent, sig)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )
                .map_err(backend)?;
            let mut fts = tx
                .prepare_cached("INSERT INTO events_fts (rowid, text) VALUES (?1, ?2)")
                .map_err(backend)?;
            for e in events {
                let body = serde_json::to_string(e).map_err(|err| StoreError::Backend(err.to_string()))?;
                let inserted = ins
                    .execute(rusqlite::params![
                        e.id,
                        e.ts.to_rfc3339_opts(SecondsFormat::Micros, true),
                        e.run,
                        e.project,
                        e.kind,
                        e.level().rank(),
                        e.parent,
                        body,
                        grouping::is_agent(e),
                        grouping::is_failure(e).then(|| grouping::signature(e)),
                    ])
                    .map_err(backend)?;
                if inserted == 1 {
                    let seq = tx.last_insert_rowid();
                    fts.execute(rusqlite::params![seq, searchable_text(e)]).map_err(backend)?;
                }
                stored.push(inserted == 1);
            }
        }
        tx.commit().map_err(backend)?;
        Ok(stored)
    }

    fn query(&self, q: &Query) -> Result<Vec<Envelope>, StoreError> {
        let mut sql = String::from("SELECT body FROM events WHERE 1 = 1");
        let mut args: Vec<Sql> = Vec::new();
        if let Some(p) = &q.project {
            let mut all = vec![p.clone()];
            all.extend(q.also.iter().cloned());
            sql.push_str(&in_projects("project", &all, &mut args));
        }
        if q.failures {
            sql.push_str(" AND sig IS NOT NULL");
        }
        match q.expected_filter() {
            Some(false) => sql.push_str(" AND expected IS NULL"),
            Some(true) => sql.push_str(" AND expected IS NOT NULL"),
            None => {}
        }
        if let Some(r) = &q.run {
            sql.push_str(" AND run = ?");
            args.push(Sql::Text(r.clone()));
        }
        if let Some(k) = &q.kind {
            match k.strip_suffix('*') {
                Some(prefix) => {
                    sql.push_str(" AND kind LIKE ? ESCAPE '\\'");
                    args.push(Sql::Text(format!("{}%", escape_like(prefix))));
                }
                None => {
                    sql.push_str(" AND kind = ?");
                    args.push(Sql::Text(k.clone()));
                }
            }
        }
        if let Some(l) = q.level {
            sql.push_str(" AND level >= ?");
            args.push(Sql::Integer(i64::from(l.rank())));
        }
        if let Some(text) = q.q.as_deref().and_then(fts_query) {
            sql.push_str(" AND seq IN (SELECT rowid FROM events_fts WHERE events_fts MATCH ?)");
            args.push(Sql::Text(text));
        }
        if let Some(after) = &q.after {
            sql.push_str(" AND seq > COALESCE((SELECT seq FROM events WHERE id = ?), 0)");
            args.push(Sql::Text(after.clone()));
        }
        if let Some(before) = &q.before {
            sql.push_str(" AND seq < COALESCE((SELECT seq FROM events WHERE id = ?), 0)");
            args.push(Sql::Text(before.clone()));
        }
        sql.push_str(" ORDER BY seq DESC LIMIT ?");
        args.push(Sql::Integer(i64::try_from(q.limit()).unwrap_or(i64::MAX)));

        self.read(|conn| {
            let mut stmt = conn.prepare_cached(&sql).map_err(backend)?;
            let rows = stmt
                .query_map(params_from_iter(args), |r| r.get::<_, String>(0))
                .map_err(backend)?;
            let mut out = Vec::new();
            for body in rows {
                out.push(decode(&body.map_err(backend)?)?);
            }
            out.reverse();
            Ok(out)
        })
    }

    fn runs(&self, f: &RunFilter) -> Result<Vec<RunSummary>, StoreError> {
        // Bookkeeping events (updates, resumes) don't make a run "active". Newest first by the
        // time of the run's last event (ts is fixed-width RFC 3339, so text order is time order),
        // not by when glintd received it: a late batch of an old run stays where it happened.
        // Runs that end at the same instant keep ingest order. A run is an agent session when
        // every event in it came from a coding agent; its errors are program failures only.
        let mut args: Vec<Sql> = Vec::new();
        let mut filter = in_projects("project", &f.projects, &mut args);
        // A trace's runs: the browser page (`browser-<trace>`) and every run with an event that
        // names the trace. Only asked for one run's links, so a scan is fine.
        if let Some(t) = f.trace.as_ref().filter(|t| t.len() == 32 && t.bytes().all(|b| b.is_ascii_hexdigit())) {
            filter.push_str(" AND run IN (SELECT run FROM events WHERE json_extract(body, '$.meta.trace') = ? UNION SELECT ?)");
            args.push(Sql::Text(t.to_ascii_lowercase()));
            args.push(Sql::Text(format!("browser-{}", t.to_ascii_lowercase())));
        } else if f.trace.is_some() {
            return Ok(Vec::new());
        }
        let having = match f.agents {
            Some(true) => " HAVING MIN(agent) = 1",
            Some(false) => " HAVING MIN(agent) = 0",
            None => "",
        };
        args.push(Sql::Integer(i64::try_from(f.limit).unwrap_or(i64::MAX)));
        let sql = format!(
            "SELECT g.run, g.project, g.first, g.last, g.n, g.errors, e.id,
                    json_extract(f.body, '$.origin.file'),
                    CASE WHEN f.kind = 'core.log' THEN json_extract(f.body, '$.payload.message') END,
                    COALESCE(CASE WHEN e.kind = 'core.measure' AND e.parent IS NULL THEN json_extract(e.body, '$.payload.name') END,
                             json_extract(f.body, '$.meta.label')),
                    g.agent, json_extract(f.body, '$.origin.cwd'), json_extract(f.body, '$.origin.host'),
                    json_extract(f.body, '$.origin.pid'), json_extract(f.body, '$.origin.runtime'),
                    json_extract(f.body, '$.origin.worktree'), g.expected,
                    COALESCE(json_extract(f.body, '$.meta.trace'), json_extract(e.body, '$.meta.trace'))
             FROM (SELECT run, MAX(project) AS project, MIN(ts) AS first, MAX(ts) AS last,
                          COUNT(*) AS n, SUM(sig IS NOT NULL AND expected IS NULL) AS errors,
                          SUM(expected IS NOT NULL) AS expected, MAX(seq) AS last_seq,
                          MIN(seq) AS first_seq, MIN(agent) AS agent
                   FROM events
                   WHERE kind NOT IN ('core.update', 'ctl.resume'){filter}
                   GROUP BY run{having}
                   ORDER BY last DESC, last_seq DESC
                   LIMIT ?) g
             JOIN events e ON e.seq = g.last_seq
             JOIN events f ON f.seq = g.first_seq
             ORDER BY g.last DESC, g.last_seq DESC"
        );
        let clip = |h: Option<String>| h.map(|h| h.chars().take(120).collect::<String>());
        self.read(|conn| {
            let mut stmt = conn.prepare_cached(&sql).map_err(backend)?;
            let rows = stmt
                .query_map(params_from_iter(args), |r| {
                    let mut s = RunSummary {
                        run: r.get(0)?,
                        project: r.get(1)?,
                        first: r.get(2)?,
                        last: r.get(3)?,
                        events: r.get::<_, i64>(4)?.try_into().unwrap_or(0),
                        errors: r.get::<_, Option<i64>>(5)?.unwrap_or(0).try_into().unwrap_or(0),
                        last_id: r.get(6)?,
                        file: r.get(7)?,
                        head: clip(r.get(8)?),
                        name: clip(r.get(9)?),
                        agent: r.get::<_, i64>(10)? == 1,
                        cwd: r.get(11)?,
                        host: r.get(12)?,
                        pid: r.get::<_, Option<i64>>(13)?.and_then(|p| u32::try_from(p).ok()),
                        runtime: r.get(14)?,
                        worktree: r.get(15)?,
                        expected: r.get::<_, Option<i64>>(16)?.unwrap_or(0).try_into().unwrap_or(0),
                        kind: String::new(),
                        trace: r.get(17)?,
                    };
                    s.kind = grouping::run_kind(&s).to_owned();
                    Ok(s)
                })
                .map_err(backend)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(backend)
        })
    }

    fn problems(&self, f: &ProblemFilter) -> Result<Vec<Problem>, StoreError> {
        // One project (with the names folded into it): one row per signature; all projects: one
        // per project and signature.
        let mut args: Vec<Sql> = Vec::new();
        let mut filter = in_projects("project", &f.projects, &mut args);
        if let Some(since) = f.since {
            filter.push_str(" AND ts >= ?");
            args.push(Sql::Text(since.to_rfc3339_opts(SecondsFormat::Micros, true)));
        }
        if let Some(sig) = &f.signature {
            filter.push_str(" AND sig = ?");
            args.push(Sql::Text(sig.clone()));
        }
        filter.push_str(if f.expected { " AND expected IS NOT NULL" } else { " AND expected IS NULL" });
        let group = if f.projects.is_empty() { "project, sig" } else { "sig" };
        args.push(Sql::Integer(i64::try_from(f.limit.max(1)).unwrap_or(i64::MAX)));
        let sql = format!(
            "SELECT g.sig, g.n, g.runs, g.first, g.last, e.body
             FROM (SELECT sig, COUNT(*) AS n, COUNT(DISTINCT run) AS runs, MIN(ts) AS first, MAX(ts) AS last, MAX(seq) AS last_seq
                   FROM events WHERE sig IS NOT NULL{filter}
                   GROUP BY {group} ORDER BY last DESC, last_seq DESC LIMIT ?) g
             JOIN events e ON e.seq = g.last_seq
             ORDER BY g.last DESC, g.last_seq DESC"
        );
        self.read(|conn| {
            let mut stmt = conn.prepare_cached(&sql).map_err(backend)?;
            let rows = stmt
                .query_map(params_from_iter(args), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?))
                })
                .map_err(backend)?;
            let mut out = Vec::new();
            for row in rows {
                let (signature, n, runs, first, last, body) = row.map_err(backend)?;
                let e = decode(&body)?;
                out.push(Problem {
                    signature,
                    title: grouping::title(&e),
                    kind: e.kind.clone(),
                    count: n.try_into().unwrap_or(0),
                    runs: runs.try_into().unwrap_or(0),
                    first,
                    last,
                    last_id: e.id.clone(),
                    last_run: e.run.clone(),
                    file: e.origin.file.clone(),
                    line: e.origin.line,
                    system: e.origin.extra.get("system") == Some(&Value::Bool(true)),
                    handled: e.meta.extra.get("handled") == Some(&Value::Bool(true)),
                    project: e.project,
                });
            }
            Ok(out)
        })
    }

    fn problem_keys(&self, since: DateTime<Utc>) -> Result<Vec<(String, String)>, StoreError> {
        let since = since.to_rfc3339_opts(SecondsFormat::Micros, true);
        self.read(|conn| {
            let mut st = conn.prepare_cached("SELECT DISTINCT project, sig FROM events WHERE sig IS NOT NULL AND expected IS NULL AND ts >= ?1").map_err(backend)?;
            let rows = st.query_map([&since], |r| Ok((r.get(0)?, r.get(1)?))).map_err(backend)?;
            rows.collect::<Result<_, _>>().map_err(backend)
        })
    }

    fn project_prefs(&self) -> Result<std::collections::HashMap<String, ProjectPrefs>, StoreError> {
        self.read(|conn| {
            let mut st = conn.prepare_cached("SELECT project, pinned, hidden, runner FROM project_prefs").map_err(backend)?;
            let rows = st
                .query_map([], |r| Ok((r.get::<_, String>(0)?, ProjectPrefs { pinned: r.get(1)?, hidden: r.get(2)?, runner: r.get(3)? })))
                .map_err(backend)?;
            rows.collect::<Result<_, _>>().map_err(backend)
        })
    }

    fn set_project_prefs(&self, project: &str, p: &ProjectPrefs) -> Result<(), StoreError> {
        let conn = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        if *p == ProjectPrefs::default() {
            conn.execute("DELETE FROM project_prefs WHERE project = ?1", [project]).map_err(backend)?;
        } else {
            conn.execute(
                "INSERT INTO project_prefs (project, pinned, hidden, runner) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (project) DO UPDATE SET pinned = excluded.pinned, hidden = excluded.hidden, runner = excluded.runner",
                rusqlite::params![project, p.pinned, p.hidden, p.runner],
            )
            .map_err(backend)?;
        }
        Ok(())
    }

    fn clear_projects(&self, projects: &[String]) -> Result<u64, StoreError> {
        if projects.is_empty() {
            return Ok(0);
        }
        let mut args = Vec::new();
        let cond = in_projects("project", projects, &mut args);
        let n = self.delete_where(&format!("1 = 1{cond}"), &args)?;
        let conn = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        let mut del = conn.prepare_cached("DELETE FROM project_prefs WHERE project = ?1").map_err(backend)?;
        for p in projects {
            del.execute([p]).map_err(backend)?;
        }
        Ok(n)
    }

    fn record_activity(&self, activity: &[Activity]) -> Result<(), StoreError> {
        let mut conn = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        let tx = conn.transaction().map_err(backend)?;
        {
            let mut ins = tx
                .prepare_cached(
                    "INSERT INTO agent_activity (ts, agent, session, project, action, tool, duration_ms, result_bytes, is_error, detail)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )
                .map_err(backend)?;
            let mut read = tx.prepare_cached("INSERT INTO agent_reads (activity, event_id) VALUES (?1, ?2)").map_err(backend)?;
            let mut count = tx
                .prepare_cached(&format!(
                    "UPDATE agent_activity SET error_events = (SELECT count(*) FROM agent_reads r JOIN events e ON e.id = r.event_id
                     WHERE r.activity = ?1 AND {FAILURE}) WHERE seq = ?1"
                ))
                .map_err(backend)?;
            for a in activity {
                ins.execute(rusqlite::params![
                    a.ts.to_rfc3339_opts(SecondsFormat::Micros, true),
                    a.agent,
                    a.session,
                    a.project,
                    a.action,
                    a.tool,
                    a.duration_ms.and_then(|v| i64::try_from(v).ok()),
                    a.result_bytes.and_then(|v| i64::try_from(v).ok()),
                    a.is_error,
                    (!a.detail.is_null()).then(|| a.detail.to_string()),
                ])
                .map_err(backend)?;
                let seq = tx.last_insert_rowid();
                for id in &a.events {
                    read.execute(rusqlite::params![seq, id]).map_err(backend)?;
                }
                if !a.events.is_empty() {
                    count.execute([seq]).map_err(backend)?;
                }
            }
        }
        tx.commit().map_err(backend)
    }

    fn activity_since(&self, since: DateTime<Utc>) -> Result<Vec<Activity>, StoreError> {
        let since = since.to_rfc3339_opts(SecondsFormat::Micros, true);
        self.read(|conn| {
            let mut st = conn
                .prepare_cached(
                    "SELECT a.seq, a.ts, a.agent, a.session,
                            COALESCE(a.project, (SELECT e.project FROM agent_reads r JOIN events e ON e.id = r.event_id
                                                 WHERE r.activity = a.seq ORDER BY r.rowid LIMIT 1)),
                            a.action, a.tool, a.duration_ms, a.result_bytes, a.is_error, a.error_events, a.detail
                     FROM agent_activity a WHERE a.ts >= ?1 ORDER BY a.seq",
                )
                .map_err(backend)?;
            let rows = st
                .query_map([&since], |r| {
                    let ts: String = r.get(1)?;
                    let detail: Option<String> = r.get(11)?;
                    Ok((
                        r.get::<_, i64>(0)?,
                        Activity {
                            ts: DateTime::parse_from_rfc3339(&ts).map(|t| t.with_timezone(&Utc)).unwrap_or_default(),
                            agent: r.get(2)?,
                            session: r.get(3)?,
                            project: r.get(4)?,
                            action: r.get(5)?,
                            tool: r.get(6)?,
                            duration_ms: r.get::<_, Option<i64>>(7)?.and_then(|v| u64::try_from(v).ok()),
                            result_bytes: r.get::<_, Option<i64>>(8)?.and_then(|v| u64::try_from(v).ok()),
                            is_error: r.get(9)?,
                            events: Vec::new(),
                            error_events: r.get::<_, i64>(10)?.try_into().unwrap_or(0),
                            detail: detail.and_then(|d| serde_json::from_str(&d).ok()).unwrap_or(Value::Null),
                        },
                    ))
                })
                .map_err(backend)?;
            let mut out: Vec<(i64, Activity)> = rows.collect::<Result<_, _>>().map_err(backend)?;
            let Some(first) = out.first().map(|(s, _)| *s) else { return Ok(Vec::new()) };
            let mut st = conn
                .prepare_cached("SELECT activity, event_id FROM agent_reads WHERE activity >= ?1 ORDER BY rowid")
                .map_err(backend)?;
            let reads = st.query_map([first], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map_err(backend)?;
            let index: std::collections::HashMap<i64, usize> = out.iter().enumerate().map(|(i, (s, _))| (*s, i)).collect();
            for row in reads {
                let (seq, id) = row.map_err(backend)?;
                if let Some(i) = index.get(&seq) {
                    out[*i].1.events.push(id);
                }
            }
            Ok(out.into_iter().map(|(_, a)| a).collect())
        })
    }

    fn failures_since(&self, since: DateTime<Utc>) -> Result<Vec<Failure>, StoreError> {
        let since = since.to_rfc3339_opts(SecondsFormat::Micros, true);
        self.read(|conn| {
            let mut st = conn
                .prepare_cached(&format!("SELECT e.id, e.ts, e.project, e.run FROM events e WHERE e.ts >= ?1 AND {FAILURE} ORDER BY e.seq"))
                .map_err(backend)?;
            let rows = st
                .query_map([&since], |r| {
                    let ts: String = r.get(1)?;
                    Ok(Failure {
                        id: r.get(0)?,
                        ts: DateTime::parse_from_rfc3339(&ts).map(|t| t.with_timezone(&Utc)).unwrap_or_default(),
                        project: r.get(2)?,
                        run: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    })
                })
                .map_err(backend)?;
            rows.collect::<Result<_, _>>().map_err(backend)
        })
    }

    fn session_reads(&self, since: DateTime<Utc>) -> Result<Vec<(String, String, String)>, StoreError> {
        let since = since.to_rfc3339_opts(SecondsFormat::Micros, true);
        self.read(|conn| {
            let mut st = conn
                .prepare_cached(
                    "SELECT a.agent, a.session, r.event_id FROM agent_activity a JOIN agent_reads r ON r.activity = a.seq
                     WHERE a.ts >= ?1 AND a.session IS NOT NULL ORDER BY a.seq, r.rowid",
                )
                .map_err(backend)?;
            let rows = st.query_map([&since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(backend)?;
            rows.collect::<Result<_, _>>().map_err(backend)
        })
    }

    fn reads_in_run(&self, run: &str) -> Result<Vec<EventRead>, StoreError> {
        self.read(|conn| {
            let mut st = conn
                .prepare_cached(
                    "SELECT r.event_id, a.agent, min(a.ts),
                            CASE WHEN a.action = 'mcp.call' THEN 'mcp' ELSE 'hook' END AS via
                     FROM events e JOIN agent_reads r ON r.event_id = e.id JOIN agent_activity a ON a.seq = r.activity
                     WHERE e.run = ?1 AND a.action IN ('mcp.call', 'hook.context', 'hook.stop_guard')
                     GROUP BY r.event_id, a.agent, via",
                )
                .map_err(backend)?;
            let rows = st
                .query_map([run], |r| {
                    let ts: String = r.get(2)?;
                    Ok(EventRead {
                        event: r.get(0)?,
                        agent: r.get(1)?,
                        ts: DateTime::parse_from_rfc3339(&ts).map(|t| t.with_timezone(&Utc)).unwrap_or_default(),
                        via: r.get(3)?,
                    })
                })
                .map_err(backend)?;
            rows.collect::<Result<_, _>>().map_err(backend)
        })
    }

    fn get(&self, id: &str) -> Result<Option<Envelope>, StoreError> {
        self.read(|conn| {
            let mut stmt = conn.prepare_cached("SELECT body FROM events WHERE id = ?1").map_err(backend)?;
            let mut rows = stmt.query([id]).map_err(backend)?;
            match rows.next().map_err(backend)? {
                Some(row) => decode(&row.get::<_, String>(0).map_err(backend)?).map(Some),
                None => Ok(None),
            }
        })
    }

    fn eval_add(&self, cases: &[EvalCase]) -> Result<usize, StoreError> {
        let mut conn = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        let tx = conn.transaction().map_err(backend)?;
        let mut added = 0;
        {
            let mut st = tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO eval_cases (id, dataset, project, source_event, created, label, note, input, reference)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                )
                .map_err(backend)?;
            for c in cases {
                added += st
                    .execute(rusqlite::params![
                        c.id,
                        c.dataset,
                        c.project,
                        c.source_event,
                        c.created,
                        c.label.as_str(),
                        c.note,
                        c.input.to_string(),
                        c.reference.as_ref().map(Value::to_string),
                    ])
                    .map_err(backend)?;
            }
        }
        tx.commit().map_err(backend)?;
        Ok(added)
    }

    fn eval_list(&self, dataset: &str, project: Option<&str>) -> Result<Vec<EvalCase>, StoreError> {
        self.read(|conn| {
            let mut st = conn
                .prepare_cached(
                    "SELECT id, dataset, project, source_event, created, label, note, input, reference FROM eval_cases
                     WHERE dataset = ?1 AND (?2 IS NULL OR project = ?2) ORDER BY seq",
                )
                .map_err(backend)?;
            let rows = st
                .query_map(rusqlite::params![dataset, project], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, Option<String>>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, Option<String>>(8)?,
                    ))
                })
                .map_err(backend)?;
            let mut out = Vec::new();
            for row in rows {
                let (id, dataset, project, source_event, created, label, note, input, reference) = row.map_err(backend)?;
                let json = |s: &str| serde_json::from_str::<Value>(s).map_err(|e| StoreError::Corrupt(e.to_string()));
                out.push(EvalCase {
                    id,
                    dataset,
                    project,
                    source_event,
                    created,
                    input: json(&input)?,
                    reference: reference.as_deref().map(json).transpose()?,
                    label: Label::parse(&label).unwrap_or_default(),
                    note,
                });
            }
            Ok(out)
        })
    }

    fn eval_datasets(&self, project: Option<&str>) -> Result<Vec<DatasetSummary>, StoreError> {
        self.read(|conn| {
            let mut st = conn
                .prepare_cached(
                    "SELECT dataset, count(*), sum(label = 'fail'), sum(label = 'pass'), max(created) FROM eval_cases
                     WHERE ?1 IS NULL OR project = ?1 GROUP BY dataset ORDER BY max(seq) DESC",
                )
                .map_err(backend)?;
            let rows = st
                .query_map([project], |r| {
                    Ok(DatasetSummary {
                        dataset: r.get(0)?,
                        cases: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                        fail: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
                        pass: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
                        last: r.get(4)?,
                    })
                })
                .map_err(backend)?;
            rows.collect::<Result<_, _>>().map_err(backend)
        })
    }

    fn eval_remove(&self, dataset: &str, ids: &[String]) -> Result<usize, StoreError> {
        let conn = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        if ids.is_empty() {
            return conn.execute("DELETE FROM eval_cases WHERE dataset = ?1", [dataset]).map_err(backend);
        }
        let mut n = 0;
        for id in ids {
            n += conn
                .execute("DELETE FROM eval_cases WHERE dataset = ?1 AND id = ?2", [dataset, id.as_str()])
                .map_err(backend)?;
        }
        Ok(n)
    }

    fn mark_test_run(&self, t: &TestRun, projects: &[String]) -> Result<u64, StoreError> {
        // Failures between the command's start and end, in a run that began after it started: a
        // process the test command ran. A server that was already up keeps its failures.
        let mut args = vec![Sql::Text(t.id.clone()), Sql::Text(t.id.clone()), Sql::Text(t.started.clone()), Sql::Text(t.ended.clone())];
        let filter = in_projects("e.project", projects, &mut args);
        args.push(Sql::Text(t.started.clone()));
        let sql = format!(
            "UPDATE events SET expected = ?, body = json_set(body, '$.meta.expected', ?)
             WHERE seq IN (SELECT e.seq FROM events e
                           WHERE e.sig IS NOT NULL AND e.expected IS NULL AND e.agent = 0
                             AND e.ts >= ? AND e.ts <= ?{filter}
                             AND NOT EXISTS (SELECT 1 FROM events o WHERE o.run = e.run AND o.ts < ?)
                             -- A failed test, or a run whose test summary counts failures, says the
                             -- tests did not pass, whatever the agent's shell reported (`| tail`,
                             -- `|| true`, no exit code): those stay open.
                             AND json_extract(e.body, '$.meta.label') IS NOT 'test failed'
                             AND NOT EXISTS (SELECT 1 FROM events t WHERE t.run = e.run AND t.kind = 'core.measure'
                                             AND (COALESCE(json_extract(t.body, '$.payload.test.failed'), 0) > 0
                                                  OR COALESCE(json_extract(t.body, '$.payload.test.errors'), 0) > 0)))"
        );
        let conn = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        let tx = conn.unchecked_transaction().map_err(backend)?;
        let n = tx.execute(&sql, params_from_iter(args)).map_err(backend)?;
        if n > 0 {
            tx.execute(
                "INSERT OR REPLACE INTO test_runs (id, project, command, cwd, started, ended, source, session)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                rusqlite::params![t.id, t.project, t.command, t.cwd, t.started, t.ended, t.source, t.session],
            )
            .map_err(backend)?;
        }
        tx.commit().map_err(backend)?;
        Ok(n as u64)
    }

    fn test_runs(&self, f: &TestRunFilter) -> Result<Vec<TestRun>, StoreError> {
        let mut args: Vec<Sql> = Vec::new();
        let mut filter = in_projects("t.project", &f.projects, &mut args);
        if let Some(id) = &f.id {
            filter.push_str(" AND t.id = ?");
            args.push(Sql::Text(id.clone()));
        }
        if let Some(run) = &f.run {
            filter.push_str(" AND EXISTS (SELECT 1 FROM events e WHERE e.expected = t.id AND e.run = ?)");
            args.push(Sql::Text(run.clone()));
        }
        args.push(Sql::Integer(i64::try_from(f.limit.max(1)).unwrap_or(i64::MAX)));
        let sql = format!(
            "SELECT t.id, t.project, t.command, t.cwd, t.started, t.ended, t.source, t.session FROM test_runs t
             WHERE 1 = 1{filter} ORDER BY t.ended DESC LIMIT ?"
        );
        self.read(|conn| {
            let mut runs: Vec<TestRun> = {
                let mut st = conn.prepare_cached(&sql).map_err(backend)?;
                st.query_map(params_from_iter(args), |r| {
                    Ok(TestRun {
                        id: r.get(0)?,
                        project: r.get(1)?,
                        command: r.get(2)?,
                        cwd: r.get(3)?,
                        started: r.get(4)?,
                        ended: r.get(5)?,
                        source: r.get(6)?,
                        session: r.get(7)?,
                        ..TestRun::default()
                    })
                })
                .map_err(backend)?
                .collect::<Result<_, _>>()
                .map_err(backend)?
            };
            let mut groups = conn
                .prepare_cached(
                    "SELECT g.sig, g.n, e.body FROM (SELECT sig, COUNT(*) AS n, MAX(seq) AS last_seq FROM events
                                                     WHERE expected = ?1 GROUP BY sig) g
                     JOIN events e ON e.seq = g.last_seq ORDER BY g.last_seq DESC",
                )
                .map_err(backend)?;
            // New: no earlier passing test run of the project had it.
            let mut before = conn
                .prepare_cached(
                    "SELECT EXISTS (SELECT 1 FROM events WHERE project = ?1 AND sig = ?2 AND expected IS NOT NULL
                                    AND expected <> ?3 AND ts < ?4)",
                )
                .map_err(backend)?;
            let mut run_ids = conn.prepare_cached("SELECT DISTINCT run FROM events WHERE expected = ?1").map_err(backend)?;
            for t in &mut runs {
                let rows: Vec<(String, i64, String)> = groups
                    .query_map([&t.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                    .map_err(backend)?
                    .collect::<Result<_, _>>()
                    .map_err(backend)?;
                for (signature, n, body) in rows {
                    let e = decode(&body)?;
                    let seen: bool = before.query_row(rusqlite::params![e.project, signature, t.id, t.started], |r| r.get(0)).map_err(backend)?;
                    let (file, line) = grouping::throw_site(&e);
                    t.failures.push(TestFailure {
                        title: grouping::title(&e),
                        kind: e.kind.clone(),
                        count: n.try_into().unwrap_or(0),
                        last_id: e.id.clone(),
                        file,
                        line,
                        new: !seen,
                        signature,
                    });
                }
                t.runs = run_ids.query_map([&t.id], |r| r.get(0)).map_err(backend)?.collect::<Result<_, _>>().map_err(backend)?;
            }
            Ok(runs)
        })
    }
}

fn backend(e: rusqlite::Error) -> StoreError {
    StoreError::Backend(e.to_string())
}

fn decode(body: &str) -> Result<Envelope, StoreError> {
    serde_json::from_str(body).map_err(|e| StoreError::Corrupt(e.to_string()))
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// Turns free text into an FTS5 query that cannot be a syntax error: every word is quoted,
/// all must match, the last one as a prefix so results follow typing.
fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| format!("\"{}\"", w.replace('"', "\"\"")))
        .collect();
    if words.is_empty() {
        return None;
    }
    Some(format!("{}*", words.join(" ")))
}

/// Kind, label, source file and every string, number and key in the payload, capped.
fn searchable_text(e: &Envelope) -> String {
    let mut out = String::new();
    out.push_str(&e.kind);
    for s in [&e.meta.label, &e.origin.file].into_iter().flatten() {
        out.push(' ');
        out.push_str(s);
    }
    collect_strings(&e.payload, &mut out, &mut std::collections::HashSet::new());
    if out.len() > FTS_TEXT_MAX {
        let mut cut = FTS_TEXT_MAX;
        while !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
    }
    out
}

fn collect_strings<'a>(v: &'a Value, out: &mut String, seen: &mut std::collections::HashSet<&'a str>) {
    if out.len() > FTS_TEXT_MAX {
        return;
    }
    fn push<'a>(s: &'a str, out: &mut String, seen: &mut std::collections::HashSet<&'a str>) {
        if seen.insert(s) {
            out.push(' ');
            out.push_str(s);
        }
    }
    match v {
        Value::String(s) => push(s, out, seen),
        Value::Number(n) => {
            out.push(' ');
            out.push_str(&n.to_string());
        }
        Value::Array(items) => items.iter().for_each(|i| collect_strings(i, out, seen)),
        Value::Object(map) => map.iter().for_each(|(k, v)| {
            push(k, out, seen);
            collect_strings(v, out, seen);
        }),
        Value::Bool(_) | Value::Null => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_corrupt_file_is_moved_aside_and_a_fresh_store_opens() {
        let dir = std::env::temp_dir().join(format!("glint-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("glint.db");
        std::fs::write(&db, b"this is not a sqlite database, just some bytes that are long enough to look like a header").unwrap();
        assert!(matches!(SqliteStore::open(&db), Err(StoreError::Corrupt(_))));
        let (store, aside) = SqliteStore::open_or_recover(&db).unwrap();
        let aside = aside.expect("moved aside");
        assert!(aside.file_name().unwrap().to_string_lossy().starts_with("glint.db.corrupt-"));
        assert!(std::fs::read(&aside).unwrap().starts_with(b"this is not"));
        assert_eq!(store.stats().unwrap().0, 0);
        drop(store);
        // A healthy database is opened as it is.
        let (_, again) = SqliteStore::open_or_recover(&db).unwrap();
        assert!(again.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
    use glint_core::Normaliser;
    use glint_protocol::{BodyFormat, Level, parse_body};

    fn events(json: &str) -> Vec<Envelope> {
        let mut n = Normaliser::new();
        parse_body(json.as_bytes(), BodyFormat::Json)
            .unwrap()
            .into_iter()
            .map(|r| n.normalise(r.unwrap(), chrono::Utc::now()))
            .collect()
    }

    #[test]
    fn migration_moves_stored_inline_code_out_of_its_repository() {
        let s = SqliteStore::open_in_memory().unwrap();
        // As stored by a glintd before inline code had a project of its own.
        s.insert(&events(
            r#"[{"kind":"core.exception","level":"error","project":"glint","payload":{"class":"FileNotFoundError","message":"x"},"origin":{"file":"/repo/glint/<stdin>","line":2}},
                {"kind":"core.exception","level":"error","project":"glint","payload":{"class":"KeyError","message":"y"},"origin":{"file":"/repo/glint/app.py","line":9}},
                {"kind":"core.log","level":"error","project":"glint","payload":{"message":"z"},"origin":{"file":"[eval]","lang":"agent"}}]"#,
        ))
        .unwrap();
        {
            let c = s.writer.lock().unwrap();
            c.execute_batch("PRAGMA user_version = 1;").unwrap();
            migrate(&c).unwrap();
            let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(v, 4);
        }
        let all = s.query(&Query { limit: Some(10), ..Default::default() }).unwrap();
        let project_of = |f: &str| all.iter().find(|e| e.origin.file.as_deref() == Some(f)).map(|e| e.project.clone()).unwrap();
        assert_eq!(project_of("/repo/glint/<stdin>"), grouping::INLINE_PROJECT);
        assert_eq!(project_of("/repo/glint/app.py"), "glint");
        assert_eq!(project_of("[eval]"), "glint", "an agent's event stays");
        let probs = s.problems(&ProblemFilter { projects: vec!["glint".into()], limit: 10, ..Default::default() }).unwrap();
        assert_eq!(probs.len(), 1, "only the repository's own failure");
    }

    #[test]
    fn eval_cases_add_list_summarise_remove() {
        let s = SqliteStore::open_in_memory().unwrap();
        let calls = events(
            r#"[{"kind":"llm.call","project":"shop","payload":{"model":"m","messages":[{"role":"user","content":"a"}],"error":"boom"}},
                {"kind":"llm.call","project":"shop","payload":{"model":"m","messages":[{"role":"user","content":"b"}]}}]"#,
        );
        let mk = |e: &Envelope, l| EvalCase::from_call(e, "smoke", l, None).unwrap();
        assert_eq!(s.eval_add(&[mk(&calls[0], Label::Fail), mk(&calls[1], Label::Pass)]).unwrap(), 2);
        // The same call twice in one dataset is one case.
        assert_eq!(s.eval_add(&[mk(&calls[0], Label::Fail)]).unwrap(), 0);
        let list = s.eval_list("smoke", Some("shop")).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].input["messages"][0]["content"], "a");
        assert_eq!(list[0].reference.as_ref().unwrap()["error"], "boom");
        assert_eq!(list[1].label, Label::Pass);
        assert!(s.eval_list("smoke", Some("other")).unwrap().is_empty());
        let ds = s.eval_datasets(None).unwrap();
        assert_eq!((ds[0].dataset.as_str(), ds[0].cases, ds[0].fail, ds[0].pass), ("smoke", 2, 1, 1));
        assert_eq!(s.eval_remove("smoke", std::slice::from_ref(&list[0].id)).unwrap(), 1);
        assert_eq!(s.eval_remove("smoke", &[]).unwrap(), 1);
        assert!(s.eval_datasets(None).unwrap().is_empty());
        // Pruning events leaves cases alone.
        assert_eq!(s.eval_add(&[mk(&calls[0], Label::Fail)]).unwrap(), 1);
        s.prune(None, Some(1)).unwrap();
        assert_eq!(s.eval_list("smoke", None).unwrap().len(), 1);
    }

    fn sample() -> SqliteStore {
        let s = SqliteStore::open_in_memory().unwrap();
        s.insert(&events(
            r#"[
              {"kind":"core.log","payload":{"message":"user signed in"},"project":"shop","run":"r1"},
              {"kind":"sql.query","payload":{"sql":"select * from orders"},"project":"shop","run":"r1","meta":{"level":"warn"}},
              {"kind":"core.exception","payload":{"class":"TypeError","message":"undefined is not a function"},"project":"blog","run":"r2"}
            ]"#,
        ))
        .unwrap();
        s
    }

    fn q(json: &str) -> Query {
        serde_json::from_str(json).unwrap()
    }

    fn kinds(v: &[Envelope]) -> Vec<&str> {
        v.iter().map(|e| e.kind.as_str()).collect()
    }

    #[test]
    fn round_trips_whole_envelopes_in_insertion_order() {
        let s = sample();
        let all = s.query(&Query::default()).unwrap();
        assert_eq!(kinds(&all), ["core.log", "sql.query", "core.exception"]);
        assert_eq!(s.get(&all[1].id).unwrap().as_ref(), Some(&all[1]));
        assert!(s.get("missing").unwrap().is_none());
    }

    #[test]
    fn filters_combine() {
        let s = sample();
        assert_eq!(kinds(&s.query(&q(r#"{"project":"shop"}"#)).unwrap()), ["core.log", "sql.query"]);
        assert_eq!(kinds(&s.query(&q(r#"{"kind":"sql.*"}"#)).unwrap()), ["sql.query"]);
        assert_eq!(kinds(&s.query(&q(r#"{"kind":"core.log"}"#)).unwrap()), ["core.log"]);
        assert_eq!(kinds(&s.query(&q(r#"{"level":"warn"}"#)).unwrap()), ["sql.query", "core.exception"]);
        assert_eq!(kinds(&s.query(&q(r#"{"run":"r2"}"#)).unwrap()), ["core.exception"]);
    }

    #[test]
    fn full_text_search_is_safe_and_prefix_matches() {
        let s = sample();
        assert_eq!(kinds(&s.query(&q(r#"{"q":"orde"}"#)).unwrap()), ["sql.query"]);
        assert_eq!(kinds(&s.query(&q(r#"{"q":"undefined func"}"#)).unwrap()), ["core.exception"]);
        // FTS5 syntax characters must not cause errors.
        assert!(s.query(&q(r#"{"q":"\"AND( * NEAR"}"#)).unwrap().is_empty());
    }

    #[test]
    fn search_finds_a_value_deep_in_a_big_payload() {
        // About 1 MB of repeated records: keys repeat, values differ. The last record's SKU sits
        // far past the first 64 KB of the payload's text.
        let orders: Vec<_> = (0..2000)
            .map(|i| serde_json::json!({ "id": i, "sku": format!("SKU-{i:05}"), "customer": { "name": format!("Customer {i}"), "note": "x".repeat(400) } }))
            .collect();
        let batch = serde_json::json!([{ "kind": "core.value", "payload": { "value": { "orders": orders } } }]).to_string();
        let s = SqliteStore::open_in_memory().unwrap();
        s.insert(&events(&batch)).unwrap();
        assert_eq!(s.query(&q(r#"{"q":"SKU-01999"}"#)).unwrap().len(), 1);
    }

    #[test]
    fn limit_keeps_the_newest_and_after_pages_forward() {
        let s = sample();
        let all = s.query(&Query::default()).unwrap();
        assert_eq!(kinds(&s.query(&q(r#"{"limit":2}"#)).unwrap()), ["sql.query", "core.exception"]);
        let after = Query { after: Some(all[0].id.clone()), ..Default::default() };
        assert_eq!(kinds(&s.query(&after).unwrap()), ["sql.query", "core.exception"]);
    }

    #[test]
    fn runs_summarise_newest_first() {
        let s = sample();
        let runs = s.runs(&RunFilter::project(None, 10)).unwrap();
        assert_eq!(runs.iter().map(|r| r.run.as_str()).collect::<Vec<_>>(), ["r2", "r1"]);
        assert_eq!((runs[0].events, runs[0].errors), (1, 1));
        assert_eq!((runs[1].events, runs[1].errors, runs[1].project.as_str()), (2, 0, "shop"));
        assert_eq!(s.runs(&RunFilter::project(Some("shop"), 10)).unwrap().len(), 1);
        let all = s.query(&Query::default()).unwrap();
        assert_eq!(runs[0].last_id, all[2].id);
    }

    #[test]
    fn runs_order_by_last_event_time_not_arrival() {
        let s = SqliteStore::open_in_memory().unwrap();
        // "late" arrives last but happened first; "a" and "b" end at the same instant.
        s.insert(&events(
            r#"[
              {"kind":"core.log","payload":{"message":"x"},"run":"a","ts":"2026-01-02T10:00:00Z"},
              {"kind":"core.log","payload":{"message":"x"},"run":"b","ts":"2026-01-02T10:00:00Z"},
              {"kind":"core.log","payload":{"message":"x"},"run":"new","ts":"2026-01-02T11:00:00.5Z"},
              {"kind":"core.log","payload":{"message":"x"},"run":"late","ts":"2026-01-01T09:00:00Z"}
            ]"#,
        ))
        .unwrap();
        let order = |n| s.runs(&RunFilter::project(None, n)).unwrap().into_iter().map(|r| r.run).collect::<Vec<_>>();
        assert_eq!(order(10), ["new", "b", "a", "late"]);
        // The limit keeps the newest by time, not the last to arrive.
        assert_eq!(order(1), ["new"]);
    }

    #[test]
    fn runs_are_named_by_their_root_measure_else_their_first_label() {
        let s = SqliteStore::open_in_memory().unwrap();
        // A request run sends its root measure last, when the request ends.
        s.insert(&events(
            r#"[
              {"id":"q1","kind":"sql.query","payload":{"sql":"select 1"},"run":"req","parent":"m1","ts":"2026-01-02T10:00:00Z"},
              {"id":"m1","kind":"core.measure","payload":{"name":"POST /checkout","duration_ms":3},"run":"req","ts":"2026-01-02T10:00:01Z"},
              {"kind":"core.value","payload":{"value":1},"meta":{"label":"cart"},"run":"labelled","ts":"2026-01-02T09:00:00Z"},
              {"kind":"core.value","payload":{"value":1},"run":"plain","ts":"2026-01-02T08:00:00Z"}
            ]"#,
        ))
        .unwrap();
        let names = s.runs(&RunFilter::project(None, 10)).unwrap().into_iter().map(|r| (r.run, r.name)).collect::<Vec<_>>();
        assert_eq!(
            names,
            [("req".into(), Some("POST /checkout".into())), ("labelled".into(), Some("cart".into())), ("plain".into(), None)]
        );
    }

    #[test]
    fn a_page_and_the_requests_it_made_share_a_trace() {
        let s = SqliteStore::open_in_memory().unwrap();
        let t = "4bf92f3577b34da6a3ce929d0e0e4736";
        s.insert(&events(&format!(
            r#"[
              {{"kind":"core.log","payload":{{"message":"/admin"}},"meta":{{"label":"page","trace":"{t}"}},"origin":{{"runtime":"browser"}},"run":"browser-{t}","ts":"2026-01-02T10:00:00Z"}},
              {{"kind":"sql.query","payload":{{"sql":"select 1"}},"run":"php-1","parent":"m1","ts":"2026-01-02T10:00:01Z"}},
              {{"id":"m1","kind":"core.measure","payload":{{"name":"GET /wp-json/x","duration_ms":3}},"meta":{{"trace":"{t}"}},"run":"php-1","ts":"2026-01-02T10:00:02Z"}},
              {{"kind":"core.measure","payload":{{"name":"GET /other","duration_ms":3}},"run":"php-2","ts":"2026-01-02T10:00:03Z"}}
            ]"#
        )))
        .unwrap();
        let of = |trace: &str| s.runs(&RunFilter { trace: Some(trace.into()), limit: 10, ..Default::default() }).unwrap();
        let linked = of(t);
        assert_eq!(linked.iter().map(|r| r.run.as_str()).collect::<Vec<_>>(), ["php-1".to_owned(), format!("browser-{t}")]);
        assert!(linked.iter().all(|r| r.trace.as_deref() == Some(t)), "the trace is on the summary, from the first or the root event");
        assert!(of("nope").is_empty() && of(&"0".repeat(31)).is_empty());
        let all = s.runs(&RunFilter::project(None, 10)).unwrap();
        assert_eq!(all.iter().find(|r| r.run == "php-2").unwrap().trace, None);
    }

    #[test]
    fn failures_group_into_problems_and_agent_sessions_are_not_program_runs() {
        let s = SqliteStore::open_in_memory().unwrap();
        let mut list = String::from("[");
        for i in 0..5 {
            list.push_str(&format!(
                r#"{{"kind":"core.exception","payload":{{"class":"KeyError","message":"'sku{i}'"}},"run":"r{i}","project":"shop","origin":{{"file":"/s/app.py","line":42,"fn":"total"}},"ts":"2026-01-02T10:00:0{i}Z"}},"#
            ));
        }
        list.push_str(r#"{"kind":"core.log","payload":{"message":"Cart 7 gone"},"meta":{"level":"error"},"run":"r9","project":"shop","ts":"2026-01-02T11:00:00Z"},
            {"kind":"agent.tool_result","payload":{"tool":"Bash","error":"exit 1"},"meta":{"level":"error"},"origin":{"lang":"agent"},"run":"sess","project":"shop","ts":"2026-01-02T12:00:00Z"},
            {"kind":"core.update","payload":{"target":"x"},"meta":{"level":"error"},"run":"r1","project":"shop","ts":"2026-01-02T12:00:00Z"}]"#);
        s.insert(&events(&list)).unwrap();
        let p = s.problems(&ProblemFilter { projects: vec!["shop".into()], limit: 10, ..Default::default() }).unwrap();
        assert_eq!(p.iter().map(|x| (x.title.as_str(), x.count, x.runs)).collect::<Vec<_>>(), [("Cart 7 gone", 1, 1), ("KeyError: 'sku4'", 5, 5)]);
        assert_eq!((p[1].last_run.as_str(), p[1].file.as_deref(), p[1].first.as_str()), ("r4", Some("/s/app.py"), "2026-01-02T10:00:00.000000Z"));
        let programs = s.runs(&RunFilter { agents: Some(false), limit: 50, ..Default::default() }).unwrap();
        assert!(programs.iter().all(|r| r.run != "sess" && r.kind == "script"));
        let sessions = s.runs(&RunFilter { agents: Some(true), limit: 50, ..Default::default() }).unwrap();
        assert_eq!(sessions.iter().map(|r| (r.run.as_str(), r.errors, r.kind.as_str())).collect::<Vec<_>>(), [("sess", 0, "agent")]);
        let failures = s.query(&q(r#"{"failures":true}"#)).unwrap();
        assert_eq!(failures.len(), 6, "not the agent's tool error, not the update");
        let keys = s.problem_keys(chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap().into()).unwrap();
        assert_eq!(keys.len(), 2);
    }

    #[test]
    fn project_prefs_and_clearing_a_project() {
        let s = sample();
        s.set_project_prefs("shop", &ProjectPrefs { pinned: true, hidden: false, runner: Some("vitest".into()) }).unwrap();
        assert!(s.project_prefs().unwrap()["shop"].pinned);
        assert_eq!(s.project_prefs().unwrap()["shop"].runner.as_deref(), Some("vitest"));
        assert_eq!(s.clear_projects(&["shop".into()]).unwrap(), 2);
        assert!(s.project_prefs().unwrap().is_empty());
        let left = s.query(&Query::default()).unwrap();
        assert!(left.iter().all(|e| e.project == "blog") && !left.is_empty());
        let also = Query { project: Some("blog".into()), also: vec!["shop".into()], ..Default::default() };
        assert_eq!(s.query(&also).unwrap().len(), left.len());
    }

    #[test]
    fn an_older_database_is_migrated_without_losing_events() {
        let dir = std::env::temp_dir().join(format!("glint-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.db");
        {
            // The schema before version 1, with a program failure and an agent's tool error.
            let c = Connection::open(&path).unwrap();
            c.execute_batch(SCHEMA).unwrap();
            for e in events(
                r#"[{"kind":"core.exception","payload":{"class":"E","message":"m"},"run":"r1","project":"shop","origin":{"file":"/s/a.py","fn":"f"}},
                    {"kind":"agent.tool_result","payload":{"error":"exit 1"},"meta":{"level":"error"},"origin":{"lang":"agent"},"run":"sess","project":"shop"}]"#,
            ) {
                c.execute(
                    "INSERT INTO events (id, ts, run, project, kind, level, parent, body) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7)",
                    rusqlite::params![e.id, e.ts.to_rfc3339_opts(SecondsFormat::Micros, true), e.run, e.project, e.kind, e.level().rank(), serde_json::to_string(&e).unwrap()],
                )
                .unwrap();
            }
        }
        let s = SqliteStore::open(&path).unwrap();
        assert_eq!(s.query(&Query::default()).unwrap().len(), 2);
        let p = s.problems(&ProblemFilter { limit: 10, ..Default::default() }).unwrap();
        assert_eq!(p.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(), ["E: m"]);
        let runs = s.runs(&RunFilter { limit: 10, ..Default::default() }).unwrap();
        assert_eq!(runs.iter().map(|r| (r.run.as_str(), r.errors, r.agent)).collect::<Vec<_>>(), [("sess", 0, true), ("r1", 1, false)]);
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn before_pages_backward() {
        let s = sample();
        let all = s.query(&Query::default()).unwrap();
        let q = Query { before: Some(all[2].id.clone()), ..Default::default() };
        assert_eq!(kinds(&s.query(&q).unwrap()), ["core.log", "sql.query"]);
    }

    #[test]
    fn duplicate_ids_are_ignored() {
        let s = SqliteStore::open_in_memory().unwrap();
        let e = events(r#"[{"id":"same","kind":"core.value","payload":1},{"id":"same","kind":"core.value","payload":2}]"#);
        s.insert(&e).unwrap();
        let all = s.query(&Query::default()).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].payload, 1);
        assert_eq!(all[0].level(), Level::Debug);
    }

    #[test]
    fn file_store_reads_through_second_connection() {
        let dir = std::env::temp_dir().join(format!("glint-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        let _ = std::fs::remove_file(&path);
        let s = SqliteStore::open(&path).unwrap();
        s.insert(&events(r#"{"kind":"core.value","payload":"hi"}"#)).unwrap();
        assert_eq!(s.query(&Query::default()).unwrap().len(), 1);
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agent_activity_round_trips_counts_failures_and_goes_with_the_events() {
        let s = sample();
        let all = s.query(&Query::default()).unwrap();
        let (log, exc) = (all[0].id.clone(), all[2].id.clone());
        let mut a = Activity::new("claude-code", glint_core::agents::MCP_CALL);
        a.tool = Some("glint_events".into());
        a.events = vec![log.clone(), exc.clone()];
        a.duration_ms = Some(12);
        let mut b = Activity::new("claude-code", glint_core::agents::HOOK_CONTEXT);
        b.events = vec![exc.clone()];
        b.detail = serde_json::json!({ "failures": 1 });
        s.record_activity(&[a, b]).unwrap();

        let since = chrono::Utc::now() - chrono::Duration::hours(1);
        let got = s.activity_since(since).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].events, [log.clone(), exc.clone()]);
        assert_eq!(got[0].error_events, 1);
        assert_eq!(got[0].project.as_deref(), Some("shop"), "from the first event read");
        assert_eq!(got[1].detail["failures"], 1);
        let fails = s.failures_since(since).unwrap();
        assert_eq!(fails.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), [exc.as_str()]);
        let reads = s.reads_in_run("r2").unwrap();
        assert_eq!(reads.len(), 2, "once over MCP, once by a hook");
        assert!(reads.iter().all(|r| r.event == exc));

        s.clear().unwrap();
        assert!(s.activity_since(since).unwrap().is_empty());
    }

    #[test]
    fn prune_bytes_keeps_the_database_under_its_cap_and_the_newest_events() {
        let s = SqliteStore::open_in_memory().unwrap();
        let text = "lorem ipsum dolor sit amet ".repeat(400); // ~10 KB, indexed too
        for i in 0..300 {
            s.insert(&events(&format!(r#"{{"id":"e{i:03}","kind":"core.text","payload":{{"text":"{text}"}}}}"#))).unwrap();
        }
        let before = s.used_bytes().unwrap();
        assert!(before > 4_000_000, "{before}");
        assert_eq!(s.prune_bytes(0).unwrap(), 0, "0 means no cap");
        assert_eq!(s.prune_bytes(before * 2).unwrap(), 0, "under the cap");
        let cap = 2_000_000;
        let removed = s.prune_bytes(cap).unwrap();
        assert!(removed > 100 && removed < 300, "{removed}");
        assert!(s.used_bytes().unwrap() <= cap, "{}", s.used_bytes().unwrap());
        assert!(s.get("e299").unwrap().is_some(), "the newest stay");
        assert!(s.get("e000").unwrap().is_none(), "the oldest go");
        let fts: i64 = s.writer.lock().unwrap().query_row("SELECT count(*) FROM events_fts", [], |r| r.get(0)).unwrap();
        assert_eq!(u64::try_from(fts).unwrap(), 300 - removed);
    }

    #[test]
    fn prune_keeps_the_newest_and_the_search_index_in_step() {
        let s = SqliteStore::open_in_memory().unwrap();
        let mut n = glint_core::Normaliser::new();
        let old = chrono::Utc::now() - chrono::Duration::days(30);
        let mk = |i: usize, ts: chrono::DateTime<chrono::Utc>, n: &mut glint_core::Normaliser| {
            let inc = glint_protocol::parse_body(format!(r#"{{"kind":"core.log","payload":{{"message":"needle {i}"}}}}"#).as_bytes(), glint_protocol::BodyFormat::Json).unwrap().remove(0).unwrap();
            let mut e = n.normalise(inc, ts);
            e.ts = ts;
            e
        };
        let events: Vec<_> = (0..10).map(|i| mk(i, if i < 4 { old } else { chrono::Utc::now() }, &mut n)).collect();
        s.insert(&events).unwrap();
        assert_eq!(s.prune(Some(7), None).unwrap(), 4, "older than a week");
        assert_eq!(s.prune(None, Some(5)).unwrap(), 1, "beyond the cap");
        assert_eq!(s.stats().unwrap().0, 5);
        let hits = s.query(&Query { q: Some("needle".into()), ..Query::default() }).unwrap();
        assert_eq!(hits.len(), 5, "search sees only what is left");
        assert_eq!(s.prune(Some(7), Some(5)).unwrap(), 0);
    }
}
