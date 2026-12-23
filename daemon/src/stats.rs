use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate};
use rusqlite::{params, Connection, OptionalExtension};

use crate::process::AppIdentity;
use crate::protocol::{AppStatsEntry, StatsRange, TrafficBucket, TrafficStatsResponse};

#[cfg(target_os = "macos")]
pub const DEFAULT_STATS_DB_PATH: &str = "/Library/Application Support/nnShaper/traffic.db";
#[cfg(target_os = "windows")]
pub const DEFAULT_STATS_DB_PATH: &str = r"C:\ProgramData\nnShaper\traffic.db";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const DEFAULT_STATS_DB_PATH: &str = "traffic.db";

pub const OTHER_APP_KEY: &str = "system:other";
pub const OTHER_APP_NAME: &str = "Other Processes";

const FLUSH_INTERVAL: Duration = Duration::from_secs(30);
const HOURLY_RETENTION_DAYS: i64 = 7;
const DAILY_RETENTION_DAYS: i64 = 90;

#[derive(Debug, Clone)]
struct AppMetaDelta {
    app_id: String,
    name: String,
    bundle_path: Option<String>,
    last_seen_unix_ms: u64,
}

#[derive(Default)]
struct PendingDeltas {
    global_hourly: HashMap<String, (u64, u64)>,
    global_daily: HashMap<String, (u64, u64)>,
    global_monthly: HashMap<String, (u64, u64)>,
    app_hourly: HashMap<(String, String), (u64, u64)>,
    app_daily: HashMap<(String, String), (u64, u64)>,
    app_monthly: HashMap<(String, String), (u64, u64)>,
    app_meta: HashMap<String, AppMetaDelta>,
    last_flush: Option<Instant>,
}

impl PendingDeltas {
    fn is_empty(&self) -> bool {
        self.global_hourly.is_empty()
            && self.global_daily.is_empty()
            && self.global_monthly.is_empty()
            && self.app_hourly.is_empty()
            && self.app_daily.is_empty()
            && self.app_monthly.is_empty()
            && self.app_meta.is_empty()
    }

    fn take_all(&mut self) -> PendingDeltas {
        self.last_flush = Some(Instant::now());
        PendingDeltas {
            global_hourly: std::mem::take(&mut self.global_hourly),
            global_daily: std::mem::take(&mut self.global_daily),
            global_monthly: std::mem::take(&mut self.global_monthly),
            app_hourly: std::mem::take(&mut self.app_hourly),
            app_daily: std::mem::take(&mut self.app_daily),
            app_monthly: std::mem::take(&mut self.app_monthly),
            app_meta: std::mem::take(&mut self.app_meta),
            last_flush: None,
        }
    }
}

/// Lock ordering (deadlock-free): `op_lock` -> `pending` (unlocked before `db`) -> `db`.
/// Hot-path `record_*` methods only touch `pending` and never perform disk I/O.
pub struct StatsStore {
    op_lock: Mutex<()>,
    pending: Mutex<PendingDeltas>,
    db: Mutex<Connection>,
    last_prune_day: Mutex<Option<String>>,
    path_display: String,
}

impl std::fmt::Debug for StatsStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StatsStore")
            .field("path", &self.path_display)
            .finish()
    }
}

pub fn normalize_app_identity(identity: &AppIdentity) -> (String, String, String, Option<String>) {
    let trimmed = identity.app_id.trim();
    if trimmed.is_empty() || trimmed.starts_with("pid:") {
        return (
            OTHER_APP_KEY.to_string(),
            OTHER_APP_KEY.to_string(),
            OTHER_APP_NAME.to_string(),
            None,
        );
    }

    let key = if cfg!(target_os = "windows") {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    };

    let name = if identity.name.trim().is_empty() {
        trimmed.to_string()
    } else {
        identity.name.clone()
    };

    (key, trimmed.to_string(), name, identity.bundle_path.clone())
}

fn current_local_buckets() -> (String, String, String) {
    let now = Local::now();
    (
        now.format("%Y-%m-%dT%H").to_string(),
        now.format("%Y-%m-%d").to_string(),
        now.format("%Y-%m").to_string(),
    )
}

fn shift_year_month(year: i32, month: u32, delta_months: i32) -> (i32, u32) {
    let total = year * 12 + (month as i32 - 1) + delta_months;
    let new_year = total.div_euclid(12);
    let new_month = (total.rem_euclid(12) + 1) as u32;
    (new_year, new_month)
}

fn parse_year_month(ym: &str) -> Option<(i32, u32)> {
    let (y_str, m_str) = ym.split_once('-')?;
    let y = y_str.parse::<i32>().ok()?;
    let m = m_str.parse::<u32>().ok()?;
    if (1..=12).contains(&m) {
        Some((y, m))
    } else {
        None
    }
}

fn month_key(year: i32, month: u32) -> String {
    format!("{year:04}-{month:02}")
}

fn month_label(year: i32, month: u32) -> String {
    format!("{:02}-{month:02}", year.rem_euclid(100))
}

fn to_sql_bytes(v: u64) -> i64 {
    v.min(i64::MAX as u64) as i64
}

fn from_sql_bytes(v: i64) -> u64 {
    v.max(0) as u64
}

fn init_connection(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA busy_timeout = 3000;

        CREATE TABLE IF NOT EXISTS app_meta (
            app_key TEXT PRIMARY KEY,
            app_id TEXT NOT NULL,
            name TEXT NOT NULL,
            bundle_path TEXT,
            last_seen_unix_ms INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS app_hourly (
            bucket_hour TEXT NOT NULL,
            app_key TEXT NOT NULL,
            rx_bytes INTEGER NOT NULL DEFAULT 0,
            tx_bytes INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (bucket_hour, app_key)
        );

        CREATE TABLE IF NOT EXISTS app_daily (
            bucket_day TEXT NOT NULL,
            app_key TEXT NOT NULL,
            rx_bytes INTEGER NOT NULL DEFAULT 0,
            tx_bytes INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (bucket_day, app_key)
        );

        CREATE TABLE IF NOT EXISTS global_hourly (
            bucket_hour TEXT PRIMARY KEY,
            rx_bytes INTEGER NOT NULL DEFAULT 0,
            tx_bytes INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS global_daily (
            bucket_day TEXT PRIMARY KEY,
            rx_bytes INTEGER NOT NULL DEFAULT 0,
            tx_bytes INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS app_monthly (
            bucket_month TEXT NOT NULL,
            app_key TEXT NOT NULL,
            rx_bytes INTEGER NOT NULL DEFAULT 0,
            tx_bytes INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (bucket_month, app_key)
        );

        CREATE TABLE IF NOT EXISTS global_monthly (
            bucket_month TEXT PRIMARY KEY,
            rx_bytes INTEGER NOT NULL DEFAULT 0,
            tx_bytes INTEGER NOT NULL DEFAULT 0
        );

        CREATE INDEX IF NOT EXISTS idx_app_hourly_app ON app_hourly (app_key, bucket_hour);
        CREATE INDEX IF NOT EXISTS idx_app_daily_app ON app_daily (app_key, bucket_day);
        CREATE INDEX IF NOT EXISTS idx_app_monthly_app ON app_monthly (app_key, bucket_month);
        ",
    )?;
    backfill_monthly_from_daily(conn)
}

fn backfill_monthly_from_daily(conn: &Connection) -> rusqlite::Result<()> {
    let global_monthly_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM global_monthly", [], |r| r.get(0))?;
    if global_monthly_count == 0 {
        conn.execute(
            "INSERT INTO global_monthly (bucket_month, rx_bytes, tx_bytes)
             SELECT substr(bucket_day, 1, 7), SUM(rx_bytes), SUM(tx_bytes)
             FROM global_daily
             GROUP BY substr(bucket_day, 1, 7)",
            [],
        )?;
    }

    let app_monthly_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM app_monthly", [], |r| r.get(0))?;
    if app_monthly_count == 0 {
        conn.execute(
            "INSERT INTO app_monthly (bucket_month, app_key, rx_bytes, tx_bytes)
             SELECT substr(bucket_day, 1, 7), app_key, SUM(rx_bytes), SUM(tx_bytes)
             FROM app_daily
             GROUP BY substr(bucket_day, 1, 7), app_key",
            [],
        )?;
    }
    Ok(())
}

fn open_db(path: Option<PathBuf>) -> (Connection, String) {
    if let Some(p) = path {
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(err) = fs::create_dir_all(parent) {
                    eprintln!(
                        "nnshaperd stats failed to create dir {}: {err}; using in-memory db",
                        parent.display()
                    );
                    let mem = Connection::open_in_memory().expect("open in-memory sqlite");
                    let _ = init_connection(&mem);
                    return (mem, "memory-fallback".to_string());
                }
            }
        }
        match Connection::open(&p) {
            Ok(conn) => {
                if let Err(err) = init_connection(&conn) {
                    eprintln!(
                        "nnshaperd stats failed to initialize {}: {err}; using in-memory db",
                        p.display()
                    );
                    let mem = Connection::open_in_memory().expect("open in-memory sqlite");
                    let _ = init_connection(&mem);
                    return (mem, "memory-fallback".to_string());
                }
                let display = p.display().to_string();
                eprintln!("nnshaperd stats sqlite ready at {display}");
                return (conn, display);
            }
            Err(err) => {
                eprintln!(
                    "nnshaperd stats failed to open {}: {err}; using in-memory db",
                    p.display()
                );
            }
        }
    }

    let mem = Connection::open_in_memory().expect("open in-memory sqlite");
    if let Err(err) = init_connection(&mem) {
        eprintln!("nnshaperd stats failed to init in-memory sqlite: {err}");
    }
    (mem, "in-memory".to_string())
}

fn build_bucket_spec(
    conn: &Connection,
    range: StatsRange,
    today: NaiveDate,
) -> rusqlite::Result<(&'static str, Vec<(String, String)>)> {
    let res = match range {
        StatsRange::Today => {
            let prefix = today.format("%Y-%m-%d").to_string();
            let buckets = (0..24)
                .map(|hour| (format!("{prefix}T{hour:02}"), format!("{hour:02}")))
                .collect();
            ("hour", buckets)
        }
        StatsRange::Days7 => {
            let start = today - ChronoDuration::days(6);
            let buckets = (0..7)
                .map(|offset| {
                    let d = start + ChronoDuration::days(offset);
                    (d.format("%Y-%m-%d").to_string(), d.format("%m-%d").to_string())
                })
                .collect();
            ("day", buckets)
        }
        StatsRange::Days30 => {
            let start = today - ChronoDuration::days(29);
            let buckets = (0..30)
                .map(|offset| {
                    let d = start + ChronoDuration::days(offset);
                    (d.format("%Y-%m-%d").to_string(), d.format("%m-%d").to_string())
                })
                .collect();
            ("day", buckets)
        }
        StatsRange::ThisMonth => {
            let start = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap_or(today);
            let days = (today - start).num_days().max(0);
            let buckets = (0..=days)
                .map(|offset| {
                    let d = start + ChronoDuration::days(offset);
                    (d.format("%Y-%m-%d").to_string(), d.format("%m-%d").to_string())
                })
                .collect();
            ("day", buckets)
        }
        StatsRange::Months12 => {
            let (end_y, end_m) = (today.year(), today.month());
            let buckets = (-11..=0)
                .map(|delta| {
                    let (y, m) = shift_year_month(end_y, end_m, delta);
                    (month_key(y, m), month_label(y, m))
                })
                .collect();
            ("month", buckets)
        }
        StatsRange::AllTime => {
            let (end_y, end_m) = (today.year(), today.month());
            let min_global: Option<String> =
                conn.query_row("SELECT MIN(bucket_month) FROM global_monthly", [], |r| {
                    r.get(0)
                })?;
            let min_app: Option<String> =
                conn.query_row("SELECT MIN(bucket_month) FROM app_monthly", [], |r| {
                    r.get(0)
                })?;
            let earliest = [min_global, min_app]
                .into_iter()
                .flatten()
                .filter_map(|s| parse_year_month(&s))
                .min()
                .unwrap_or((end_y, end_m));
            let start_total = earliest.0 * 12 + (earliest.1 as i32 - 1);
            let end_total = end_y * 12 + (end_m as i32 - 1);
            let span = (end_total - start_total).clamp(0, 1200);
            let buckets = (0..=span)
                .map(|offset| {
                    let (y, m) = shift_year_month(earliest.0, earliest.1, offset);
                    (month_key(y, m), month_label(y, m))
                })
                .collect();
            ("month", buckets)
        }
    };
    Ok(res)
}

impl StatsStore {
    pub fn open(path: Option<PathBuf>) -> Self {
        let (conn, path_display) = open_db(path);
        Self {
            op_lock: Mutex::new(()),
            pending: Mutex::new(PendingDeltas::default()),
            db: Mutex::new(conn),
            last_prune_day: Mutex::new(None),
            path_display,
        }
    }

    pub fn path_display(&self) -> &str {
        &self.path_display
    }

    pub fn record_global(&self, d_rx: u64, d_tx: u64) {
        if d_rx == 0 && d_tx == 0 {
            return;
        }
        let (hour_key, day_key, month_key_str) = current_local_buckets();
        self.record_global_at(&hour_key, &day_key, &month_key_str, d_rx, d_tx);
    }

    fn record_global_at(
        &self,
        hour_key: &str,
        day_key: &str,
        month_key_str: &str,
        d_rx: u64,
        d_tx: u64,
    ) {
        let Ok(mut pending) = self.pending.lock() else {
            return;
        };
        let h = pending
            .global_hourly
            .entry(hour_key.to_string())
            .or_insert((0, 0));
        h.0 = h.0.saturating_add(d_rx);
        h.1 = h.1.saturating_add(d_tx);

        let d = pending
            .global_daily
            .entry(day_key.to_string())
            .or_insert((0, 0));
        d.0 = d.0.saturating_add(d_rx);
        d.1 = d.1.saturating_add(d_tx);

        let m = pending
            .global_monthly
            .entry(month_key_str.to_string())
            .or_insert((0, 0));
        m.0 = m.0.saturating_add(d_rx);
        m.1 = m.1.saturating_add(d_tx);
    }

    pub fn record_app(&self, identity: &AppIdentity, d_rx: u64, d_tx: u64, now_unix_ms: u64) {
        if d_rx == 0 && d_tx == 0 {
            return;
        }
        let (hour_key, day_key, month_key_str) = current_local_buckets();
        self.record_app_at(
            &hour_key,
            &day_key,
            &month_key_str,
            identity,
            d_rx,
            d_tx,
            now_unix_ms,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn record_app_at(
        &self,
        hour_key: &str,
        day_key: &str,
        month_key_str: &str,
        identity: &AppIdentity,
        d_rx: u64,
        d_tx: u64,
        now_unix_ms: u64,
    ) {
        let (app_key, app_id, name, bundle_path) = normalize_app_identity(identity);
        let Ok(mut pending) = self.pending.lock() else {
            return;
        };

        let h = pending
            .app_hourly
            .entry((hour_key.to_string(), app_key.clone()))
            .or_insert((0, 0));
        h.0 = h.0.saturating_add(d_rx);
        h.1 = h.1.saturating_add(d_tx);

        let d = pending
            .app_daily
            .entry((day_key.to_string(), app_key.clone()))
            .or_insert((0, 0));
        d.0 = d.0.saturating_add(d_rx);
        d.1 = d.1.saturating_add(d_tx);

        let m = pending
            .app_monthly
            .entry((month_key_str.to_string(), app_key.clone()))
            .or_insert((0, 0));
        m.0 = m.0.saturating_add(d_rx);
        m.1 = m.1.saturating_add(d_tx);

        let meta = pending.app_meta.entry(app_key).or_insert_with(|| AppMetaDelta {
            app_id: app_id.clone(),
            name: name.clone(),
            bundle_path: bundle_path.clone(),
            last_seen_unix_ms: now_unix_ms,
        });
        if meta.bundle_path.is_none() && bundle_path.is_some() {
            meta.app_id = app_id;
            meta.name = name;
            meta.bundle_path = bundle_path;
        } else if meta.name.is_empty() && !name.is_empty() {
            meta.name = name;
        }
        if now_unix_ms > meta.last_seen_unix_ms {
            meta.last_seen_unix_ms = now_unix_ms;
        }
    }

    pub fn maybe_flush(&self) {
        let should_flush = match self.pending.lock() {
            Ok(p) => {
                if p.is_empty() {
                    false
                } else {
                    match p.last_flush {
                        Some(t) => t.elapsed() >= FLUSH_INTERVAL,
                        None => true,
                    }
                }
            }
            Err(_) => false,
        };
        if should_flush {
            self.flush_now();
        }
    }

    pub fn flush_now(&self) {
        let _op = match self.op_lock.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };

        let batch = match self.pending.lock() {
            Ok(mut p) => {
                if p.is_empty() {
                    return;
                }
                p.take_all()
            }
            Err(_) => return,
        };

        let today = Local::now().date_naive();
        let today_str = today.format("%Y-%m-%d").to_string();
        let should_prune = match self.last_prune_day.lock() {
            Ok(mut slot) => {
                if slot.as_deref() != Some(today_str.as_str()) {
                    *slot = Some(today_str);
                    true
                } else {
                    false
                }
            }
            Err(_) => false,
        };

        let Ok(mut conn) = self.db.lock() else {
            return;
        };

        if let Err(err) = apply_flush(&mut conn, batch, should_prune.then_some(today)) {
            eprintln!("nnshaperd stats flush failed: {err}");
        }
    }

    pub fn query_stats(
        &self,
        range: StatsRange,
        app_key: Option<&str>,
        top_n: Option<usize>,
    ) -> Result<TrafficStatsResponse, String> {
        self.flush_now();

        let _op = self
            .op_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let conn = self
            .db
            .lock()
            .map_err(|_| "stats db lock poisoned".to_string())?;

        let today = Local::now().date_naive();
        query_stats_with_conn(&conn, today, range, app_key, top_n)
            .map_err(|e| format!("stats query failed: {e}"))
    }

    pub fn clear_history(&self, app_key: Option<&str>) -> Result<(), String> {
        let _op = self
            .op_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let normalized_key = app_key.map(|k| {
            let trimmed = k.trim();
            if cfg!(target_os = "windows") {
                trimmed.to_ascii_lowercase()
            } else {
                trimmed.to_string()
            }
        });

        if let Ok(mut pending) = self.pending.lock() {
            match normalized_key.as_deref() {
                None => {
                    pending.global_hourly.clear();
                    pending.global_daily.clear();
                    pending.global_monthly.clear();
                    pending.app_hourly.clear();
                    pending.app_daily.clear();
                    pending.app_monthly.clear();
                    pending.app_meta.clear();
                }
                Some(k) => {
                    pending.app_hourly.retain(|(_, ak), _| ak != k);
                    pending.app_daily.retain(|(_, ak), _| ak != k);
                    pending.app_monthly.retain(|(_, ak), _| ak != k);
                    pending.app_meta.remove(k);
                }
            }
        }

        let mut conn = self
            .db
            .lock()
            .map_err(|_| "stats db lock poisoned".to_string())?;

        let tx = conn
            .transaction()
            .map_err(|e| format!("stats clear transaction failed: {e}"))?;

        match normalized_key.as_deref() {
            None => {
                tx.execute("DELETE FROM app_hourly", [])
                    .and_then(|_| tx.execute("DELETE FROM app_daily", []))
                    .and_then(|_| tx.execute("DELETE FROM app_monthly", []))
                    .and_then(|_| tx.execute("DELETE FROM app_meta", []))
                    .and_then(|_| tx.execute("DELETE FROM global_hourly", []))
                    .and_then(|_| tx.execute("DELETE FROM global_daily", []))
                    .and_then(|_| tx.execute("DELETE FROM global_monthly", []))
                    .map_err(|e| format!("stats clear failed: {e}"))?;
            }
            Some(k) => {
                tx.execute("DELETE FROM app_hourly WHERE app_key = ?1", params![k])
                    .and_then(|_| {
                        tx.execute("DELETE FROM app_daily WHERE app_key = ?1", params![k])
                    })
                    .and_then(|_| {
                        tx.execute("DELETE FROM app_monthly WHERE app_key = ?1", params![k])
                    })
                    .and_then(|_| {
                        tx.execute("DELETE FROM app_meta WHERE app_key = ?1", params![k])
                    })
                    .map_err(|e| format!("stats clear app failed: {e}"))?;
            }
        }

        tx.commit()
            .map_err(|e| format!("stats clear commit failed: {e}"))?;
        Ok(())
    }
}

fn apply_flush(
    conn: &mut Connection,
    batch: PendingDeltas,
    prune_today: Option<NaiveDate>,
) -> rusqlite::Result<()> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO global_hourly (bucket_hour, rx_bytes, tx_bytes)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(bucket_hour) DO UPDATE SET
                 rx_bytes = rx_bytes + excluded.rx_bytes,
                 tx_bytes = tx_bytes + excluded.tx_bytes",
        )?;
        for (bucket_hour, (rx, tx_b)) in batch.global_hourly {
            stmt.execute(params![bucket_hour, to_sql_bytes(rx), to_sql_bytes(tx_b)])?;
        }
    }

    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO global_daily (bucket_day, rx_bytes, tx_bytes)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(bucket_day) DO UPDATE SET
                 rx_bytes = rx_bytes + excluded.rx_bytes,
                 tx_bytes = tx_bytes + excluded.tx_bytes",
        )?;
        for (bucket_day, (rx, tx_b)) in batch.global_daily {
            stmt.execute(params![bucket_day, to_sql_bytes(rx), to_sql_bytes(tx_b)])?;
        }
    }

    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO global_monthly (bucket_month, rx_bytes, tx_bytes)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(bucket_month) DO UPDATE SET
                 rx_bytes = rx_bytes + excluded.rx_bytes,
                 tx_bytes = tx_bytes + excluded.tx_bytes",
        )?;
        for (bucket_month, (rx, tx_b)) in batch.global_monthly {
            stmt.execute(params![bucket_month, to_sql_bytes(rx), to_sql_bytes(tx_b)])?;
        }
    }

    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO app_meta (app_key, app_id, name, bundle_path, last_seen_unix_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(app_key) DO UPDATE SET
                 app_id = CASE
                     WHEN app_meta.bundle_path IS NULL AND excluded.bundle_path IS NOT NULL THEN excluded.app_id
                     ELSE app_meta.app_id
                 END,
                 name = CASE
                     WHEN app_meta.bundle_path IS NULL AND excluded.bundle_path IS NOT NULL THEN excluded.name
                     WHEN app_meta.name = '' THEN excluded.name
                     ELSE app_meta.name
                 END,
                 bundle_path = COALESCE(app_meta.bundle_path, excluded.bundle_path),
                 last_seen_unix_ms = MAX(app_meta.last_seen_unix_ms, excluded.last_seen_unix_ms)",
        )?;
        for (app_key, meta) in batch.app_meta {
            stmt.execute(params![
                app_key,
                meta.app_id,
                meta.name,
                meta.bundle_path,
                to_sql_bytes(meta.last_seen_unix_ms),
            ])?;
        }
    }

    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO app_hourly (bucket_hour, app_key, rx_bytes, tx_bytes)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(bucket_hour, app_key) DO UPDATE SET
                 rx_bytes = rx_bytes + excluded.rx_bytes,
                 tx_bytes = tx_bytes + excluded.tx_bytes",
        )?;
        for ((bucket_hour, app_key), (rx, tx_b)) in batch.app_hourly {
            stmt.execute(params![
                bucket_hour,
                app_key,
                to_sql_bytes(rx),
                to_sql_bytes(tx_b)
            ])?;
        }
    }

    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO app_daily (bucket_day, app_key, rx_bytes, tx_bytes)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(bucket_day, app_key) DO UPDATE SET
                 rx_bytes = rx_bytes + excluded.rx_bytes,
                 tx_bytes = tx_bytes + excluded.tx_bytes",
        )?;
        for ((bucket_day, app_key), (rx, tx_b)) in batch.app_daily {
            stmt.execute(params![
                bucket_day,
                app_key,
                to_sql_bytes(rx),
                to_sql_bytes(tx_b)
            ])?;
        }
    }

    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO app_monthly (bucket_month, app_key, rx_bytes, tx_bytes)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(bucket_month, app_key) DO UPDATE SET
                 rx_bytes = rx_bytes + excluded.rx_bytes,
                 tx_bytes = tx_bytes + excluded.tx_bytes",
        )?;
        for ((bucket_month, app_key), (rx, tx_b)) in batch.app_monthly {
            stmt.execute(params![
                bucket_month,
                app_key,
                to_sql_bytes(rx),
                to_sql_bytes(tx_b)
            ])?;
        }
    }

    if let Some(today) = prune_today {
        let hourly_cutoff = format!(
            "{}T00",
            (today - ChronoDuration::days(HOURLY_RETENTION_DAYS)).format("%Y-%m-%d")
        );
        let daily_cutoff = (today - ChronoDuration::days(DAILY_RETENTION_DAYS))
            .format("%Y-%m-%d")
            .to_string();
        tx.execute(
            "DELETE FROM app_hourly WHERE bucket_hour < ?1",
            params![hourly_cutoff],
        )?;
        tx.execute(
            "DELETE FROM global_hourly WHERE bucket_hour < ?1",
            params![hourly_cutoff],
        )?;
        tx.execute(
            "DELETE FROM app_daily WHERE bucket_day < ?1",
            params![daily_cutoff],
        )?;
        tx.execute(
            "DELETE FROM global_daily WHERE bucket_day < ?1",
            params![daily_cutoff],
        )?;
        // Never prune monthly rollups; keep app_meta for any app still present in monthly history.
        tx.execute(
            "DELETE FROM app_meta
             WHERE app_key NOT IN (SELECT DISTINCT app_key FROM app_daily)
               AND app_key NOT IN (SELECT DISTINCT app_key FROM app_hourly)
               AND app_key NOT IN (SELECT DISTINCT app_key FROM app_monthly)",
            [],
        )?;
    }

    tx.commit()
}

fn query_stats_with_conn(
    conn: &Connection,
    today: NaiveDate,
    range: StatsRange,
    app_key: Option<&str>,
    top_n: Option<usize>,
) -> rusqlite::Result<TrafficStatsResponse> {
    let (granularity, spec) = build_bucket_spec(conn, range, today)?;
    let start_key = spec.first().map(|(k, _)| k.clone()).unwrap_or_default();
    let end_key = spec.last().map(|(k, _)| k.clone()).unwrap_or_default();

    let selected_key = app_key
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| {
            if cfg!(target_os = "windows") {
                s.to_ascii_lowercase()
            } else {
                s.to_string()
            }
        });

    let mut series_map: HashMap<String, (u64, u64)> = HashMap::new();
    let selected_app_name = match selected_key.as_deref() {
        Some(key) => {
            let sql = match granularity {
                "hour" => {
                    "SELECT bucket_hour, rx_bytes, tx_bytes FROM app_hourly
                     WHERE app_key = ?1 AND bucket_hour >= ?2 AND bucket_hour <= ?3"
                }
                "month" => {
                    "SELECT bucket_month, rx_bytes, tx_bytes FROM app_monthly
                     WHERE app_key = ?1 AND bucket_month >= ?2 AND bucket_month <= ?3"
                }
                _ => {
                    "SELECT bucket_day, rx_bytes, tx_bytes FROM app_daily
                     WHERE app_key = ?1 AND bucket_day >= ?2 AND bucket_day <= ?3"
                }
            };
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt.query_map(params![key, start_key, end_key], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    from_sql_bytes(row.get::<_, i64>(1)?),
                    from_sql_bytes(row.get::<_, i64>(2)?),
                ))
            })?;
            for r in rows {
                let (bk, rx, tx_b) = r?;
                series_map.insert(bk, (rx, tx_b));
            }
            if key == OTHER_APP_KEY {
                Some(OTHER_APP_NAME.to_string())
            } else {
                conn.query_row(
                    "SELECT name FROM app_meta WHERE app_key = ?1",
                    params![key],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
                .or_else(|| Some(key.to_string()))
            }
        }
        None => {
            let sql = match granularity {
                "hour" => {
                    "SELECT bucket_hour, rx_bytes, tx_bytes FROM global_hourly
                     WHERE bucket_hour >= ?1 AND bucket_hour <= ?2"
                }
                "month" => {
                    "SELECT bucket_month, rx_bytes, tx_bytes FROM global_monthly
                     WHERE bucket_month >= ?1 AND bucket_month <= ?2"
                }
                _ => {
                    "SELECT bucket_day, rx_bytes, tx_bytes FROM global_daily
                     WHERE bucket_day >= ?1 AND bucket_day <= ?2"
                }
            };
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt.query_map(params![start_key, end_key], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    from_sql_bytes(row.get::<_, i64>(1)?),
                    from_sql_bytes(row.get::<_, i64>(2)?),
                ))
            })?;
            for r in rows {
                let (bk, rx, tx_b) = r?;
                series_map.insert(bk, (rx, tx_b));
            }
            None
        }
    };

    let mut total_rx_bytes = 0u64;
    let mut total_tx_bytes = 0u64;
    let buckets: Vec<TrafficBucket> = spec
        .into_iter()
        .map(|(bucket_key, label)| {
            let (rx, tx_b) = series_map.get(&bucket_key).copied().unwrap_or((0, 0));
            total_rx_bytes = total_rx_bytes.saturating_add(rx);
            total_tx_bytes = total_tx_bytes.saturating_add(tx_b);
            TrafficBucket {
                label,
                bucket_key,
                rx_bytes: rx,
                tx_bytes: tx_b,
            }
        })
        .collect();

    let (apps_total_rx_bytes, apps_total_tx_bytes): (u64, u64) = {
        let sum_sql = match granularity {
            "hour" => {
                "SELECT COALESCE(SUM(rx_bytes), 0), COALESCE(SUM(tx_bytes), 0)
                 FROM app_hourly WHERE bucket_hour >= ?1 AND bucket_hour <= ?2"
            }
            "month" => {
                "SELECT COALESCE(SUM(rx_bytes), 0), COALESCE(SUM(tx_bytes), 0)
                 FROM app_monthly WHERE bucket_month >= ?1 AND bucket_month <= ?2"
            }
            _ => {
                "SELECT COALESCE(SUM(rx_bytes), 0), COALESCE(SUM(tx_bytes), 0)
                 FROM app_daily WHERE bucket_day >= ?1 AND bucket_day <= ?2"
            }
        };
        conn.query_row(sum_sql, params![start_key, end_key], |row| {
            Ok((
                from_sql_bytes(row.get::<_, i64>(0)?),
                from_sql_bytes(row.get::<_, i64>(1)?),
            ))
        })?
    };

    let limit = top_n.unwrap_or(100).clamp(1, 500) as i64;
    let apps_sql = match granularity {
        "hour" => {
            "SELECT t.app_key,
                    COALESCE(m.app_id, t.app_key),
                    COALESCE(m.name, t.app_key),
                    m.bundle_path,
                    t.rx_sum,
                    t.tx_sum,
                    COALESCE(m.last_seen_unix_ms, 0)
             FROM (
                 SELECT app_key, SUM(rx_bytes) AS rx_sum, SUM(tx_bytes) AS tx_sum
                 FROM app_hourly
                 WHERE bucket_hour >= ?1 AND bucket_hour <= ?2
                 GROUP BY app_key
             ) t
             LEFT JOIN app_meta m ON m.app_key = t.app_key
             ORDER BY (t.rx_sum + t.tx_sum) DESC, t.app_key ASC
             LIMIT ?3"
        }
        "month" => {
            "SELECT t.app_key,
                    COALESCE(m.app_id, t.app_key),
                    COALESCE(m.name, t.app_key),
                    m.bundle_path,
                    t.rx_sum,
                    t.tx_sum,
                    COALESCE(m.last_seen_unix_ms, 0)
             FROM (
                 SELECT app_key, SUM(rx_bytes) AS rx_sum, SUM(tx_bytes) AS tx_sum
                 FROM app_monthly
                 WHERE bucket_month >= ?1 AND bucket_month <= ?2
                 GROUP BY app_key
             ) t
             LEFT JOIN app_meta m ON m.app_key = t.app_key
             ORDER BY (t.rx_sum + t.tx_sum) DESC, t.app_key ASC
             LIMIT ?3"
        }
        _ => {
            "SELECT t.app_key,
                    COALESCE(m.app_id, t.app_key),
                    COALESCE(m.name, t.app_key),
                    m.bundle_path,
                    t.rx_sum,
                    t.tx_sum,
                    COALESCE(m.last_seen_unix_ms, 0)
             FROM (
                 SELECT app_key, SUM(rx_bytes) AS rx_sum, SUM(tx_bytes) AS tx_sum
                 FROM app_daily
                 WHERE bucket_day >= ?1 AND bucket_day <= ?2
                 GROUP BY app_key
             ) t
             LEFT JOIN app_meta m ON m.app_key = t.app_key
             ORDER BY (t.rx_sum + t.tx_sum) DESC, t.app_key ASC
             LIMIT ?3"
        }
    };

    let mut stmt = conn.prepare(apps_sql)?;
    let rows = stmt.query_map(params![start_key, end_key, limit], |row| {
        Ok(AppStatsEntry {
            app_key: row.get(0)?,
            app_id: row.get(1)?,
            name: row.get(2)?,
            bundle_path: row.get(3)?,
            rx_bytes: from_sql_bytes(row.get::<_, i64>(4)?),
            tx_bytes: from_sql_bytes(row.get::<_, i64>(5)?),
            last_seen_unix_ms: from_sql_bytes(row.get::<_, i64>(6)?),
        })
    })?;

    let mut apps = Vec::new();
    for r in rows {
        apps.push(r?);
    }

    Ok(TrafficStatsResponse {
        range,
        granularity: granularity.to_string(),
        selected_app_key: selected_key,
        selected_app_name,
        total_rx_bytes,
        total_tx_bytes,
        apps_total_rx_bytes,
        apps_total_tx_bytes,
        buckets,
        apps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chrome_ident() -> AppIdentity {
        AppIdentity {
            app_id: "/Applications/Google Chrome.app".to_string(),
            name: "Google Chrome".to_string(),
            bundle_path: Some("/Applications/Google Chrome.app".to_string()),
        }
    }

    fn safari_ident() -> AppIdentity {
        AppIdentity {
            app_id: "/Applications/Safari.app".to_string(),
            name: "Safari".to_string(),
            bundle_path: Some("/Applications/Safari.app".to_string()),
        }
    }

    #[test]
    fn record_flush_and_query_ranges() {
        let store = StatsStore::open(None);
        let today = Local::now().date_naive();
        let today_str = today.format("%Y-%m-%d").to_string();
        let today_month = today.format("%Y-%m").to_string();
        let h09 = format!("{today_str}T09");
        let h14 = format!("{today_str}T14");
        let y_date = today - ChronoDuration::days(1);
        let yesterday = y_date.format("%Y-%m-%d").to_string();
        let y_month = y_date.format("%Y-%m").to_string();
        let y10 = format!("{yesterday}T10");
        let d10_date = today - ChronoDuration::days(10);
        let days10_ago = d10_date.format("%Y-%m-%d").to_string();
        let d10_month = d10_date.format("%Y-%m").to_string();
        let d10_h = format!("{days10_ago}T08");

        store.record_global_at(&h09, &today_str, &today_month, 1000, 200);
        store.record_global_at(&h14, &today_str, &today_month, 3000, 500);
        store.record_global_at(&y10, &yesterday, &y_month, 4000, 1000);
        store.record_global_at(&d10_h, &days10_ago, &d10_month, 9000, 2000);

        store.record_app_at(&h09, &today_str, &today_month, &chrome_ident(), 700, 100, 100);
        store.record_app_at(&h14, &today_str, &today_month, &chrome_ident(), 2000, 300, 200);
        store.record_app_at(&h09, &today_str, &today_month, &safari_ident(), 300, 50, 150);
        store.record_app_at(&y10, &yesterday, &y_month, &safari_ident(), 3500, 800, 90);
        store.record_app_at(&d10_h, &days10_ago, &d10_month, &chrome_ident(), 8000, 1500, 50);

        // Today: 24 hourly buckets
        let today_stats = store.query_stats(StatsRange::Today, None, None).unwrap();
        assert_eq!(today_stats.granularity, "hour");
        assert_eq!(today_stats.buckets.len(), 24);
        assert_eq!(today_stats.total_rx_bytes, 4000);
        assert_eq!(today_stats.total_tx_bytes, 700);
        assert_eq!(today_stats.buckets[9].rx_bytes, 1000);
        assert_eq!(today_stats.buckets[14].rx_bytes, 3000);
        assert_eq!(today_stats.apps_total_rx_bytes, 3000);
        assert_eq!(today_stats.apps_total_tx_bytes, 450);
        assert_eq!(today_stats.apps.len(), 2);
        assert_eq!(today_stats.apps[0].name, "Google Chrome");
        assert_eq!(today_stats.apps[0].rx_bytes, 2700);

        // Days7: 7 daily buckets (excludes 10 days ago)
        let d7 = store.query_stats(StatsRange::Days7, None, None).unwrap();
        assert_eq!(d7.granularity, "day");
        assert_eq!(d7.buckets.len(), 7);
        assert_eq!(d7.total_rx_bytes, 8000);
        assert_eq!(d7.total_tx_bytes, 1700);
        assert_eq!(d7.apps[0].name, "Safari");

        // Days30: 30 daily buckets (includes 10 days ago)
        let d30 = store.query_stats(StatsRange::Days30, None, None).unwrap();
        assert_eq!(d30.buckets.len(), 30);
        assert_eq!(d30.total_rx_bytes, 17000);
        assert_eq!(d30.total_tx_bytes, 3700);
        assert_eq!(d30.apps[0].name, "Google Chrome");

        // ThisMonth: day count matches day of month
        let tm = store.query_stats(StatsRange::ThisMonth, None, None).unwrap();
        assert_eq!(tm.buckets.len(), today.day() as usize);
    }

    #[test]
    fn drill_down_single_app() {
        let store = StatsStore::open(None);
        let today = Local::now().date_naive();
        let today_str = today.format("%Y-%m-%d").to_string();
        let today_month = today.format("%Y-%m").to_string();
        let h11 = format!("{today_str}T11");

        store.record_global_at(&h11, &today_str, &today_month, 5000, 1000);
        store.record_app_at(&h11, &today_str, &today_month, &chrome_ident(), 2500, 400, 10);
        store.record_app_at(&h11, &today_str, &today_month, &safari_ident(), 1000, 200, 20);

        let chrome = store
            .query_stats(StatsRange::Today, Some("/Applications/Google Chrome.app"), None)
            .unwrap();
        let expected_key = if cfg!(target_os = "windows") {
            "/applications/google chrome.app"
        } else {
            "/Applications/Google Chrome.app"
        };
        assert_eq!(chrome.selected_app_key.as_deref(), Some(expected_key));
        assert_eq!(chrome.selected_app_name.as_deref(), Some("Google Chrome"));
        assert_eq!(chrome.total_rx_bytes, 2500);
        assert_eq!(chrome.total_tx_bytes, 400);
        assert_eq!(chrome.buckets[11].rx_bytes, 2500);
        // App ranking still lists both apps so user can switch drill-down easily.
        assert_eq!(chrome.apps.len(), 2);
    }

    #[test]
    fn pid_identities_fold_into_other_processes() {
        let store = StatsStore::open(None);
        let today = Local::now().date_naive();
        let today_str = today.format("%Y-%m-%d").to_string();
        let today_month = today.format("%Y-%m").to_string();
        let h05 = format!("{today_str}T05");

        let p1 = AppIdentity {
            app_id: "pid:1234".to_string(),
            name: "pid:1234".to_string(),
            bundle_path: None,
        };
        let p2 = AppIdentity {
            app_id: "pid:5678".to_string(),
            name: "pid:5678".to_string(),
            bundle_path: None,
        };

        store.record_app_at(&h05, &today_str, &today_month, &p1, 100, 20, 1);
        store.record_app_at(&h05, &today_str, &today_month, &p2, 250, 30, 2);

        let stats = store.query_stats(StatsRange::Today, None, None).unwrap();
        assert_eq!(stats.apps.len(), 1);
        assert_eq!(stats.apps[0].app_key, OTHER_APP_KEY);
        assert_eq!(stats.apps[0].name, OTHER_APP_NAME);
        assert_eq!(stats.apps[0].rx_bytes, 350);
        assert_eq!(stats.apps[0].tx_bytes, 50);
    }

    #[test]
    fn clear_single_app_and_clear_all() {
        let store = StatsStore::open(None);
        let today = Local::now().date_naive();
        let today_str = today.format("%Y-%m-%d").to_string();
        let today_month = today.format("%Y-%m").to_string();
        let h07 = format!("{today_str}T07");

        store.record_global_at(&h07, &today_str, &today_month, 500, 100);
        store.record_app_at(&h07, &today_str, &today_month, &chrome_ident(), 300, 50, 1);
        store.record_app_at(&h07, &today_str, &today_month, &safari_ident(), 200, 50, 2);
        store.flush_now();

        // Also put an unflushed delta for chrome to verify pending is cleared too.
        store.record_app_at(&h07, &today_str, &today_month, &chrome_ident(), 999, 111, 3);

        store
            .clear_history(Some("/Applications/Google Chrome.app"))
            .unwrap();
        let after_single = store.query_stats(StatsRange::Today, None, None).unwrap();
        assert_eq!(after_single.total_rx_bytes, 500);
        assert_eq!(after_single.apps.len(), 1);
        assert_eq!(after_single.apps[0].name, "Safari");

        store.clear_history(None).unwrap();
        let after_all = store.query_stats(StatsRange::Today, None, None).unwrap();
        assert_eq!(after_all.total_rx_bytes, 0);
        assert_eq!(after_all.total_tx_bytes, 0);
        assert!(after_all.apps.is_empty());

        let after_all_monthly = store.query_stats(StatsRange::AllTime, None, None).unwrap();
        assert_eq!(after_all_monthly.total_rx_bytes, 0);
        assert!(after_all_monthly.apps.is_empty());
    }

    #[test]
    fn monthly_rollups_and_all_time_queries() {
        let store = StatsStore::open(None);
        let today = Local::now().date_naive();
        let (old_y, old_m) = shift_year_month(today.year(), today.month(), -14);
        let old_month = month_key(old_y, old_m);
        let old_day = format!("{old_month}-15");
        let old_hour = format!("{old_day}T10");

        let (mid_y, mid_m) = shift_year_month(today.year(), today.month(), -3);
        let mid_month = month_key(mid_y, mid_m);
        let mid_day = format!("{mid_month}-10");
        let mid_hour = format!("{mid_day}T08");

        let cur_month = month_key(today.year(), today.month());
        let cur_day = today.format("%Y-%m-%d").to_string();
        let cur_hour = format!("{cur_day}T12");

        store.record_global_at(&old_hour, &old_day, &old_month, 1000, 100);
        store.record_global_at(&mid_hour, &mid_day, &mid_month, 2000, 200);
        store.record_global_at(&cur_hour, &cur_day, &cur_month, 3000, 300);

        store.record_app_at(&old_hour, &old_day, &old_month, &chrome_ident(), 800, 80, 1);
        store.record_app_at(&mid_hour, &mid_day, &mid_month, &chrome_ident(), 1500, 150, 2);
        store.record_app_at(&cur_hour, &cur_day, &cur_month, &safari_ident(), 2500, 250, 3);

        // Flush with pruning enabled: old_day (>90d) is pruned from daily, but monthly + app_meta survive!
        store.flush_now();

        let m12 = store.query_stats(StatsRange::Months12, None, None).unwrap();
        assert_eq!(m12.granularity, "month");
        assert_eq!(m12.buckets.len(), 12);
        assert_eq!(m12.total_rx_bytes, 5000);
        assert_eq!(m12.total_tx_bytes, 500);
        assert_eq!(m12.buckets[11].bucket_key, cur_month);

        let all = store.query_stats(StatsRange::AllTime, None, None).unwrap();
        assert_eq!(all.granularity, "month");
        assert_eq!(all.buckets.len(), 15);
        assert_eq!(all.buckets[0].bucket_key, old_month);
        assert_eq!(all.total_rx_bytes, 6000);
        assert_eq!(all.total_tx_bytes, 600);
        assert_eq!(all.apps.len(), 2);

        let chrome_all = store
            .query_stats(StatsRange::AllTime, Some("/Applications/Google Chrome.app"), None)
            .unwrap();
        assert_eq!(chrome_all.selected_app_name.as_deref(), Some("Google Chrome"));
        assert_eq!(chrome_all.total_rx_bytes, 2300);
        assert_eq!(chrome_all.buckets[0].rx_bytes, 800);
    }

    #[test]
    fn backfills_monthly_tables_from_existing_daily_rows() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "
            CREATE TABLE app_meta (
                app_key TEXT PRIMARY KEY,
                app_id TEXT NOT NULL,
                name TEXT NOT NULL,
                bundle_path TEXT,
                last_seen_unix_ms INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE app_daily (
                bucket_day TEXT NOT NULL,
                app_key TEXT NOT NULL,
                rx_bytes INTEGER NOT NULL DEFAULT 0,
                tx_bytes INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (bucket_day, app_key)
            );
            CREATE TABLE global_daily (
                bucket_day TEXT PRIMARY KEY,
                rx_bytes INTEGER NOT NULL DEFAULT 0,
                tx_bytes INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO app_meta VALUES ('k1', 'k1', 'App One', NULL, 10);
            INSERT INTO global_daily VALUES ('2026-11-01', 100, 10), ('2026-11-15', 200, 20);
            INSERT INTO app_daily VALUES ('2026-11-01', 'k1', 80, 8), ('2026-11-15', 'k1', 120, 12);
            ",
        )
        .unwrap();

        init_connection(&conn).unwrap();

        let (grx, gtx): (i64, i64) = conn
            .query_row(
                "SELECT rx_bytes, tx_bytes FROM global_monthly WHERE bucket_month = '2026-11'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((grx, gtx), (300, 30));

        let (arx, atx): (i64, i64) = conn
            .query_row(
                "SELECT rx_bytes, tx_bytes FROM app_monthly WHERE bucket_month = '2026-11' AND app_key = 'k1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((arx, atx), (200, 20));
    }
}
