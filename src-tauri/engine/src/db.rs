use crate::models::{
    AppSettings, CategoryCount, FileAuditEntry, FragmentHit, GetFragmentResponse, IndexRoot,
    IndexStatsReport, RawTextResponse, ReasonCount, SavedSearch, SearchHistoryItem,
    SearchProgressEvent, SearchRequest, SearchResponse, SearchResultRecord, SearchSuggestion,
    SelectionSpan, TextWindowResponse,
};
use crate::query::{
    compile_comprehensive_prefix_query, compile_mimoscan_query, fold_with_utf16_map,
    normalize_turkish_fold,
};
use crate::smart_patterns::{find_smart_matches_in_line, parse_smart_query, SmartPatternKind};
use chrono::{Duration, Local, TimeZone};
use regex::{Regex, RegexBuilder};
use rusqlite::{params, types::Value, Connection, OpenFlags, OptionalExtension};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const MARK_START: &str = "[[H]]";
const MARK_END: &str = "[[/H]]";

pub mod maintenance;
mod roots;
const MAX_PREVIEW_CHARS: usize = 150_000;
const LARGE_BLOB_SNIPPET_SKIP_BYTES: i64 = 512 * 1024;

#[derive(Debug, Clone)]
pub struct FileUpsert {
    pub path: String,
    pub name: String,
    pub dir: String,
    pub ext: String,
    pub category: String,
    pub size: u64,
    pub last_modify: i64,
    pub created_at: i64,
    pub line_count: usize,
    pub encoding: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct ExistingFileMeta {
    pub fid: i64,
    pub last_modify: i64,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct ExistingAuditMeta {
    pub status: String,
    pub reason: String,
    pub size: u64,
    pub last_modify: i64,
    pub ocr_used: bool,
}

pub type SearchProgressCallback = Arc<dyn Fn(SearchProgressEvent) + Send + Sync>;

pub struct IndexDb {
    conn: Mutex<Connection>,
    db_path: PathBuf,
    search_cancel_epoch: AtomicU64,
    search_progress_cb: Mutex<Option<SearchProgressCallback>>,
}

impl IndexDb {
    pub fn set_search_progress_callback(&self, cb: SearchProgressCallback) {
        if let Ok(mut guard) = self.search_progress_cb.lock() {
            *guard = Some(cb);
        }
    }

    fn emit_search_progress(&self, ev: SearchProgressEvent) {
        if let Ok(guard) = self.search_progress_cb.lock() {
            if let Some(cb) = guard.as_ref() {
                cb(ev);
            }
        }
    }

    /// Devam eden tüm aramaları (epoch değişimiyle) iptal sinyali gönderir.
    pub fn cancel_active_searches(&self) {
        self.search_cancel_epoch.fetch_add(1, Ordering::SeqCst);
    }

    fn search_epoch(&self) -> u64 {
        self.search_cancel_epoch.load(Ordering::SeqCst)
    }

    fn is_search_cancelled(&self, epoch: u64) -> bool {
        self.search_cancel_epoch.load(Ordering::SeqCst) != epoch
    }
}

fn compress_zstd(text: &str) -> Vec<u8> {
    let level = if text.len() > 4 * 1024 * 1024 { 1 } else { 3 };
    zstd::encode_all(text.as_bytes(), level).unwrap_or_else(|_| text.as_bytes().to_vec())
}

fn decompress_zstd(blob: &[u8]) -> String {
    match zstd::decode_all(blob) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::from_utf8_lossy(blob).into_owned(),
    }
}

fn decompress_zstd_prefix(blob: &[u8], max_bytes: usize) -> String {
    if let Ok(dec) = zstd::stream::read::Decoder::new(blob) {
        let mut buf = Vec::with_capacity(max_bytes.min(64 * 1024));
        if dec.take(max_bytes as u64).read_to_end(&mut buf).is_ok() && !buf.is_empty() {
            return String::from_utf8_lossy(&buf).into_owned();
        }
    }
    let slice = &blob[..blob.len().min(max_bytes)];
    String::from_utf8_lossy(slice).into_owned()
}

/// Stream-decode a Zstd blob line by line with minimal RAM footprint, stopping early
/// if `on_line(line_idx_0_based, line)` returns `false`.
fn decode_zstd_lines_early<F>(blob: &[u8], mut on_line: F)
where
    F: FnMut(usize, &str) -> bool,
{
    fn pump<R: BufRead, F: FnMut(usize, &str) -> bool>(mut reader: R, mut on_line: F) {
        let mut buf = String::new();
        let mut idx = 0usize;
        loop {
            buf.clear();
            match reader.read_line(&mut buf) {
                Ok(0) => break,
                Ok(_) => {
                    while buf.ends_with('\n') || buf.ends_with('\r') {
                        buf.pop();
                    }
                    if !on_line(idx, &buf) {
                        break;
                    }
                    idx += 1;
                }
                Err(_) => break,
            }
        }
    }

    if let Ok(dec) = zstd::stream::read::Decoder::new(blob) {
        let mut reader = BufReader::with_capacity(256 * 1024, dec);
        let mut probe = String::new();
        match reader.read_line(&mut probe) {
            Ok(0) => {}
            Ok(_) => {
                while probe.ends_with('\n') || probe.ends_with('\r') {
                    probe.pop();
                }
                if on_line(0, &probe) {
                    let mut idx = 1usize;
                    let mut buf = String::new();
                    loop {
                        buf.clear();
                        match reader.read_line(&mut buf) {
                            Ok(0) => break,
                            Ok(_) => {
                                while buf.ends_with('\n') || buf.ends_with('\r') {
                                    buf.pop();
                                }
                                if !on_line(idx, &buf) {
                                    break;
                                }
                                idx += 1;
                            }
                            Err(_) => break,
                        }
                    }
                }
            }
            Err(_) => {
                // Non-zstd fallback
                pump(BufReader::new(blob), on_line);
            }
        }
    } else {
        pump(BufReader::new(blob), on_line);
    }
}

fn split_camel_and_separators(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 32);
    let mut prev: Option<char> = None;
    for ch in input.chars() {
        if let Some(p) = prev {
            let is_camel = (p.is_lowercase() && ch.is_uppercase())
                || (p.is_ascii_alphabetic() && ch.is_ascii_digit())
                || (p.is_ascii_digit() && ch.is_ascii_alphabetic());
            if is_camel {
                out.push(' ');
            }
        }
        if matches!(ch, '_' | '-' | '.' | '/' | '\\' | ':' | ',') {
            out.push(' ');
        } else {
            out.push(ch);
        }
        prev = Some(ch);
    }
    out
}

fn build_comprehensive_fts_text(name: &str, text: &str) -> String {
    let folded_name = normalize_turkish_fold(name);
    let split_name = normalize_turkish_fold(&split_camel_and_separators(name));

    // Extract camelCase split keywords from full small texts or head sample of huge texts
    let sample_limit = if text.len() <= 512 * 1024 {
        text.len()
    } else {
        let mut end = 64 * 1024;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        end
    };
    let camel_sample = normalize_turkish_fold(&split_camel_and_separators(&text[..sample_limit]));

    let mut out = String::with_capacity(
        folded_name.len() + split_name.len() + camel_sample.len() + text.len() + 16,
    );
    out.push_str(&folded_name);
    out.push(' ');
    out.push_str(&split_name);
    out.push('\n');
    let push_camel = (!camel_sample.is_empty() && sample_limit < text.len())
        || (sample_limit == text.len() && camel_sample != normalize_turkish_fold(text));
    if push_camel {
        out.push_str(&camel_sample);
        out.push('\n');
    }
    out.push_str(&normalize_turkish_fold(text));
    out
}

impl IndexDb {
    pub fn open(db_path: PathBuf) -> Result<Self, String> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("İndeks klasörü oluşturulamadı: {e}"))?;
        }

        let mut conn =
            Connection::open(&db_path).map_err(|e| format!("SQLite veritabanı açılamadı: {e}"))?;

        let _ = conn.busy_timeout(std::time::Duration::from_secs(10));

        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA temp_store = MEMORY;
            PRAGMA cache_size = -65536;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS files (
                fid INTEGER PRIMARY KEY AUTOINCREMENT,
                path TEXT NOT NULL UNIQUE COLLATE NOCASE,
                name TEXT NOT NULL,
                dir TEXT NOT NULL,
                ext TEXT NOT NULL,
                category TEXT NOT NULL,
                size INTEGER NOT NULL,
                last_modify INTEGER NOT NULL,
                created_at INTEGER NOT NULL DEFAULT 0,
                line_count INTEGER NOT NULL DEFAULT 0,
                encoding TEXT NOT NULL DEFAULT 'UTF-8',
                indexed_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_files_dir ON files(dir COLLATE NOCASE);
            CREATE INDEX IF NOT EXISTS idx_files_ext ON files(ext COLLATE NOCASE);
            CREATE INDEX IF NOT EXISTS idx_files_category ON files(category);
            CREATE INDEX IF NOT EXISTS idx_files_mtime ON files(last_modify DESC);
            CREATE INDEX IF NOT EXISTS idx_files_size ON files(size);

            CREATE TABLE IF NOT EXISTS files_raw (
                fid INTEGER PRIMARY KEY,
                txt_zstd BLOB NOT NULL
            );

            CREATE TABLE IF NOT EXISTS index_roots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                path TEXT NOT NULL UNIQUE COLLATE NOCASE,
                enabled INTEGER NOT NULL DEFAULT 1,
                last_sync INTEGER
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS search_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                query TEXT NOT NULL UNIQUE,
                used_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS saved_searches (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                query TEXT NOT NULL,
                use_regex INTEGER NOT NULL DEFAULT 0,
                name_only INTEGER NOT NULL DEFAULT 0,
                file_category TEXT NOT NULL DEFAULT 'all',
                extension TEXT NOT NULL DEFAULT '',
                size_preset TEXT NOT NULL DEFAULT 'all',
                date_preset TEXT NOT NULL DEFAULT 'all',
                filter_dir TEXT NOT NULL DEFAULT 'all',
                sort_by TEXT NOT NULL DEFAULT 'score_desc',
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS file_audit (
                path TEXT PRIMARY KEY COLLATE NOCASE,
                name TEXT NOT NULL,
                ext TEXT NOT NULL,
                category TEXT NOT NULL,
                size INTEGER NOT NULL,
                last_modify INTEGER NOT NULL DEFAULT 0,
                ocr_used INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL,
                reason TEXT NOT NULL DEFAULT '',
                updated_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_audit_status ON file_audit(status);
            ",
        )
        .map_err(|e| format!("Şema oluşturulamadı: {e}"))?;

        Self::run_migrations(&mut conn)?;

        Ok(Self {
            conn: Mutex::new(conn),
            db_path,
            search_cancel_epoch: AtomicU64::new(0),
            search_progress_cb: Mutex::new(None),
        })
    }

    /// Opens an independent read-only WAL connection so concurrent searches, filters,
    /// and previews never block on background indexing writes.
    fn open_read_conn(&self) -> Option<Connection> {
        if self.db_path.as_os_str().is_empty() || self.db_path == Path::new(":memory:") {
            return None;
        }
        let conn = Connection::open_with_flags(
            &self.db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .ok()?;
        let _ = conn.execute_batch(
            "PRAGMA temp_store = MEMORY;
             PRAGMA query_only = ON;
             PRAGMA busy_timeout = 2500;",
        );
        Some(conn)
    }

    fn with_read_conn<T, F>(&self, f: F) -> Result<T, String>
    where
        F: FnOnce(&Connection) -> Result<T, String>,
    {
        if let Some(rc) = self.open_read_conn() {
            return f(&rc);
        }
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        f(&guard)
    }

    fn record_history_nonblocking(&self, query: &str) {
        let q = query.trim();
        if q.is_empty() {
            return;
        }
        if let Ok(conn) = self.conn.try_lock() {
            let now = chrono::Utc::now().timestamp_millis();
            let _ = conn.execute(
                "INSERT INTO search_history(query, used_at) VALUES (?1, ?2)
                 ON CONFLICT(query) DO UPDATE SET used_at = excluded.used_at",
                params![q, now],
            );
        }
    }

    fn run_migrations(conn: &mut Connection) -> Result<(), String> {
        let fts_exists: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='files_dic'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map(|c| c > 0)
            .unwrap_or(false);

        if !fts_exists {
            conn.execute_batch(
                "CREATE VIRTUAL TABLE files_dic USING fts5(
                    txt_norm,
                    tokenize = 'unicode61 remove_diacritics 2 tokenchars ''_.-@''',
                    prefix = '2 3'
                );",
            )
            .map_err(|e| format!("FTS5 tablosu oluşturulamadı: {e}"))?;
        }

        let has_last_modify: bool = {
            let mut stmt = conn
                .prepare("PRAGMA table_info(file_audit)")
                .map_err(|e| e.to_string())?;
            let cols: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .collect();
            cols.iter().any(|c| c == "last_modify")
        };
        if !has_last_modify {
            let _ = conn.execute(
                "ALTER TABLE file_audit ADD COLUMN last_modify INTEGER NOT NULL DEFAULT 0",
                [],
            );
            let _ = conn.execute(
                "ALTER TABLE file_audit ADD COLUMN ocr_used INTEGER NOT NULL DEFAULT 0",
                [],
            );
        }

        let has_files_created_at: bool = {
            let mut stmt = conn
                .prepare("PRAGMA table_info(files)")
                .map_err(|e| e.to_string())?;
            let cols: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .collect();
            cols.iter().any(|c| c == "created_at")
        };
        if !has_files_created_at {
            let _ = conn.execute(
                "ALTER TABLE files ADD COLUMN created_at INTEGER NOT NULL DEFAULT 0",
                [],
            );
        }

        // Migration v4: Zstd-compressed files_raw + compact files_dic(txt_norm) + archive unblocking
        let v4_done: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'zstd_v4'",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap_or(None);

        if v4_done.is_none() {
            let mut shrank = false;
            if fts_exists {
                let cols: Vec<String> = {
                    let mut stmt = conn
                        .prepare("PRAGMA table_info(files_dic)")
                        .map_err(|e| e.to_string())?;
                    let r = stmt
                        .query_map([], |r| r.get::<_, String>(1))
                        .map_err(|e| e.to_string())?;
                    r.filter_map(Result::ok).collect()
                };

                if cols.iter().any(|c| c == "txt") {
                    let existing_rows: Vec<(i64, String)> = {
                        let mut stmt = conn
                            .prepare("SELECT rowid, txt FROM files_dic")
                            .map_err(|e| e.to_string())?;
                        let rows = stmt
                            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                            .map_err(|e| e.to_string())?;
                        rows.filter_map(Result::ok).collect()
                    };

                    let tx = conn.transaction().map_err(|e| e.to_string())?;
                    tx.execute("DROP TABLE IF EXISTS files_dic", [])
                        .map_err(|e| e.to_string())?;
                    tx.execute(
                        "CREATE VIRTUAL TABLE files_dic USING fts5(
                            txt_norm,
                            tokenize = 'unicode61 remove_diacritics 2'
                        )",
                        [],
                    )
                    .map_err(|e| e.to_string())?;

                    for (rowid, txt) in existing_rows {
                        let zstd_blob = compress_zstd(&txt);
                        let folded = normalize_turkish_fold(&txt);
                        tx.execute(
                            "INSERT OR REPLACE INTO files_raw(fid, txt_zstd) VALUES (?1, ?2)",
                            params![rowid, zstd_blob],
                        )
                        .map_err(|e| e.to_string())?;
                        tx.execute(
                            "INSERT INTO files_dic(rowid, txt_norm) VALUES (?1, ?2)",
                            params![rowid, folded],
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    tx.commit().map_err(|e| e.to_string())?;
                    shrank = true;
                }
            }

            if let Ok(Some(raw)) = conn
                .query_row(
                    "SELECT value FROM settings WHERE key = 'app_settings'",
                    [],
                    |row| row.get::<_, String>(0),
                )
                .optional()
            {
                if let Ok(mut parsed) = serde_json::from_str::<AppSettings>(&raw) {
                    parsed.auto_sync_on_startup = false;
                    parsed.index_archives = true;
                    parsed.excluded_exts.retain(|e| {
                        !matches!(
                            e.to_ascii_lowercase().as_str(),
                            "pdf"
                                | "png"
                                | "jpg"
                                | "jpeg"
                                | "gif"
                                | "webp"
                                | "bmp"
                                | "zip"
                                | "7z"
                                | "rar"
                        )
                    });
                    if parsed.max_file_size_mb < 50 {
                        parsed.max_file_size_mb = 50;
                    }
                    if let Ok(updated) = serde_json::to_string(&parsed) {
                        let _ = conn.execute(
                            "INSERT INTO settings(key, value) VALUES ('app_settings', ?1)
                             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                            params![updated],
                        );
                    }
                }
            }

            let _ = conn.execute(
                "INSERT INTO settings(key, value) VALUES ('zstd_v4', '1')
                 ON CONFLICT(key) DO UPDATE SET value = '1'",
                [],
            );

            if shrank {
                let _ = conn.execute_batch("VACUUM;");
            }
        }

        // Migration v5 (MimoScan): FTS5 prefix='2 3' B-tree index + comprehensive filename tokens + 500 MB limit
        let v5_done: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'mimoscan_v5'",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap_or(None);

        if v5_done.is_none() {
            if let Ok(Some(raw)) = conn
                .query_row(
                    "SELECT value FROM settings WHERE key = 'app_settings'",
                    [],
                    |row| row.get::<_, String>(0),
                )
                .optional()
            {
                if let Ok(mut parsed) = serde_json::from_str::<AppSettings>(&raw) {
                    if parsed.max_file_size_mb <= 50 {
                        parsed.max_file_size_mb = 500;
                    }
                    parsed.comprehensive_search = true;
                    if let Ok(updated) = serde_json::to_string(&parsed) {
                        let _ = conn.execute(
                            "INSERT INTO settings(key, value) VALUES ('app_settings', ?1)
                             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                            params![updated],
                        );
                    }
                }
            }

            if fts_exists {
                let existing_blobs: Vec<(i64, String, Vec<u8>)> = {
                    let mut stmt = conn
                        .prepare(
                            "SELECT f.fid, f.name, r.txt_zstd
                             FROM files f
                             JOIN files_raw r ON r.fid = f.fid",
                        )
                        .map_err(|e| e.to_string())?;
                    let rows = stmt
                        .query_map([], |r| {
                            Ok((
                                r.get::<_, i64>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, Vec<u8>>(2)?,
                            ))
                        })
                        .map_err(|e| e.to_string())?;
                    rows.filter_map(Result::ok).collect()
                };

                let tx = conn.transaction().map_err(|e| e.to_string())?;
                tx.execute("DROP TABLE IF EXISTS files_dic", [])
                    .map_err(|e| e.to_string())?;
                tx.execute(
                    "CREATE VIRTUAL TABLE files_dic USING fts5(
                        txt_norm,
                        tokenize = 'unicode61 remove_diacritics 2 tokenchars ''_.-@''',
                        prefix = '2 3'
                    );",
                    [],
                )
                .map_err(|e| e.to_string())?;

                for (fid, name, blob) in existing_blobs {
                    let txt = decompress_zstd(&blob);
                    let fts_txt = build_comprehensive_fts_text(&name, &txt);
                    tx.execute(
                        "INSERT INTO files_dic(rowid, txt_norm) VALUES (?1, ?2)",
                        params![fid, fts_txt],
                    )
                    .map_err(|e| e.to_string())?;
                }
                tx.commit().map_err(|e| e.to_string())?;
            }

            let _ = conn.execute(
                "INSERT INTO settings(key, value) VALUES ('mimoscan_v5', '1')
                 ON CONFLICT(key) DO UPDATE SET value = '1'",
                [],
            );
        }

        Ok(())
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn checkpoint_wal(&self) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }
    }

    pub fn get_db_file_size(&self) -> i64 {
        std::fs::metadata(&self.db_path)
            .map(|m| m.len() as i64)
            .unwrap_or(0)
    }

    pub fn get_stats(&self) -> Result<(i64, i64, i64), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let (file_count, total_bytes): (i64, i64) = conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(size), 0) FROM files",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|e| e.to_string())?;

        let root_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM index_roots WHERE enabled = 1",
                [],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;

        Ok((file_count, total_bytes, root_count))
    }

    pub fn has_pending_ocr_work(&self) -> bool {
        let Ok(conn) = self.conn.lock() else {
            return false;
        };
        let cnt: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM file_audit
                 WHERE status = 'skipped'
                   AND (category = 'image' OR reason LIKE '%OCR%')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        cnt > 0
    }

    pub fn get_settings(&self) -> Result<AppSettings, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let json: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'app_settings'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        if let Some(raw) = json {
            if let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw) {
                return Ok(parsed);
            }
        }
        Ok(AppSettings::default())
    }

    pub fn update_settings(&self, settings: &AppSettings) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let json = serde_json::to_string(settings).map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO settings(key, value) VALUES ('app_settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_file_path_by_fid(&self, fid_str: &str) -> Result<String, String> {
        let fid: i64 = fid_str
            .trim()
            .parse()
            .map_err(|_| format!("Geçersiz fid: {fid_str}"))?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row("SELECT path FROM files WHERE fid = ?1", params![fid], |r| {
            r.get(0)
        })
        .map_err(|e| format!("Dosya bulunamadı: {e}"))
    }

    pub fn upsert_batch(&self, items: &[FileUpsert]) -> Result<usize, String> {
        if items.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let now = chrono::Utc::now().timestamp_millis();

        for item in items {
            let existing_fid: Option<i64> = tx
                .query_row(
                    "SELECT fid FROM files WHERE path = ?1 COLLATE NOCASE",
                    params![item.path],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;

            let fid = if let Some(fid) = existing_fid {
                tx.execute(
                    "UPDATE files
                     SET name = ?1, dir = ?2, ext = ?3, category = ?4, size = ?5,
                         last_modify = ?6, created_at = ?7, line_count = ?8, encoding = ?9, indexed_at = ?10
                     WHERE fid = ?11",
                    params![
                        item.name,
                        item.dir,
                        item.ext,
                        item.category,
                        item.size as i64,
                        item.last_modify,
                        item.created_at,
                        item.line_count as i64,
                        item.encoding,
                        now,
                        fid
                    ],
                )
                .map_err(|e| e.to_string())?;
                tx.execute("DELETE FROM files_dic WHERE rowid = ?1", params![fid])
                    .map_err(|e| e.to_string())?;
                fid
            } else {
                tx.execute(
                    "INSERT INTO files(path, name, dir, ext, category, size, last_modify, created_at, line_count, encoding, indexed_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        item.path,
                        item.name,
                        item.dir,
                        item.ext,
                        item.category,
                        item.size as i64,
                        item.last_modify,
                        item.created_at,
                        item.line_count as i64,
                        item.encoding,
                        now
                    ],
                )
                .map_err(|e| e.to_string())?;
                tx.last_insert_rowid()
            };

            let zstd_blob = compress_zstd(&item.text);
            tx.execute(
                "INSERT OR REPLACE INTO files_raw(fid, txt_zstd) VALUES (?1, ?2)",
                params![fid, zstd_blob],
            )
            .map_err(|e| e.to_string())?;

            let fts_txt = build_comprehensive_fts_text(&item.name, &item.text);
            tx.execute(
                "INSERT INTO files_dic(rowid, txt_norm) VALUES (?1, ?2)",
                params![fid, fts_txt],
            )
            .map_err(|e| e.to_string())?;

            let ocr_used = if item.encoding.contains("OCR") { 1 } else { 0 };
            let reason = format!("İndekslendi ({})", item.encoding);
            tx.execute(
                "INSERT INTO file_audit(path, name, ext, category, size, last_modify, ocr_used, status, reason, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'indexed', ?8, ?9)
                 ON CONFLICT(path) DO UPDATE SET
                    name = excluded.name,
                    ext = excluded.ext,
                    category = excluded.category,
                    size = excluded.size,
                    last_modify = excluded.last_modify,
                    ocr_used = excluded.ocr_used,
                    status = 'indexed',
                    reason = excluded.reason,
                    updated_at = excluded.updated_at",
                params![
                    item.path,
                    item.name,
                    item.ext,
                    item.category,
                    item.size as i64,
                    item.last_modify,
                    ocr_used,
                    reason,
                    now
                ],
            )
            .map_err(|e| e.to_string())?;
        }

        tx.commit().map_err(|e| e.to_string())?;
        Ok(items.len())
    }

    pub fn upsert_audit_batch(&self, entries: &[FileAuditEntry]) -> Result<(), String> {
        if entries.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for e in entries {
            tx.execute(
                "INSERT INTO file_audit(path, name, ext, category, size, last_modify, ocr_used, status, reason, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(path) DO UPDATE SET
                    name = excluded.name,
                    ext = excluded.ext,
                    category = excluded.category,
                    size = excluded.size,
                    last_modify = excluded.last_modify,
                    ocr_used = excluded.ocr_used,
                    status = excluded.status,
                    reason = excluded.reason,
                    updated_at = excluded.updated_at",
                params![
                    e.path,
                    e.name,
                    e.ext,
                    e.category,
                    e.size as i64,
                    e.last_modify,
                    if e.ocr_used { 1 } else { 0 },
                    e.status,
                    e.reason,
                    e.updated_at
                ],
            )
            .map_err(|err| err.to_string())?;
        }
        tx.commit().map_err(|err| err.to_string())?;
        Ok(())
    }

    pub fn prune_missing_audit_for_root(
        &self,
        root_path: &str,
        seen_paths_lower: &std::collections::HashSet<String>,
    ) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let prefix_like = format!("{}%", escape_like(&normalize_dir_prefix(root_path)));
        let paths: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT path FROM file_audit WHERE path LIKE ?1 ESCAPE '^'")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![prefix_like], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };

        let missing: Vec<String> = paths
            .into_iter()
            .filter(|p| !seen_paths_lower.contains(&p.to_lowercase()))
            .collect();

        if missing.is_empty() {
            return Ok(());
        }
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for p in missing {
            tx.execute(
                "DELETE FROM file_audit WHERE path = ?1 COLLATE NOCASE",
                params![p],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_by_fids(&self, fids: &[i64]) -> Result<usize, String> {
        if fids.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for fid in fids {
            if let Ok(Some(path)) = tx
                .query_row("SELECT path FROM files WHERE fid = ?1", params![fid], |r| {
                    r.get::<_, String>(0)
                })
                .optional()
            {
                let _ = tx.execute(
                    "DELETE FROM file_audit WHERE path = ?1 COLLATE NOCASE",
                    params![path],
                );
            }
            tx.execute("DELETE FROM files_dic WHERE rowid = ?1", params![fid])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM files_raw WHERE fid = ?1", params![fid])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM files WHERE fid = ?1", params![fid])
                .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(fids.len())
    }

    pub fn delete_by_path(&self, path: &str) -> Result<bool, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let fid: Option<i64> = conn
            .query_row(
                "SELECT fid FROM files WHERE path = ?1 COLLATE NOCASE",
                params![path],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM file_audit WHERE path = ?1 COLLATE NOCASE",
            params![path],
        )
        .map_err(|e| e.to_string())?;

        if let Some(fid) = fid {
            tx.execute("DELETE FROM files_dic WHERE rowid = ?1", params![fid])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM files_raw WHERE fid = ?1", params![fid])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM files WHERE fid = ?1", params![fid])
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            Ok(true)
        } else {
            tx.commit().map_err(|e| e.to_string())?;
            Ok(false)
        }
    }

    pub fn get_index_stats_report(
        &self,
        status_filter: Option<&str>,
        search_filter: Option<&str>,
        limit: usize,
    ) -> Result<IndexStatsReport, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        let (total_audited, indexed_count, skipped_count, error_count): (i64, i64, i64, i64) = conn
            .query_row(
                "SELECT
                    COUNT(*),
                    COALESCE(SUM(CASE WHEN status = 'indexed' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN status = 'skipped' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN status = 'error' THEN 1 ELSE 0 END), 0)
                 FROM file_audit",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .map_err(|e| e.to_string())?;

        let total_indexed_bytes: i64 = conn
            .query_row("SELECT COALESCE(SUM(size), 0) FROM files", [], |r| r.get(0))
            .unwrap_or(0);

        let reason_counts = {
            let mut stmt = conn
                .prepare(
                    "SELECT reason, status, COUNT(*) as cnt
                     FROM file_audit
                     GROUP BY reason, status
                     ORDER BY cnt DESC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(ReasonCount {
                        reason: r.get(0)?,
                        status: r.get(1)?,
                        count: r.get(2)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };

        let category_counts = {
            let mut stmt = conn
                .prepare(
                    "SELECT category, COUNT(*), COALESCE(SUM(size), 0)
                     FROM files
                     GROUP BY category
                     ORDER BY COUNT(*) DESC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(CategoryCount {
                        category: r.get(0)?,
                        count: r.get(1)?,
                        total_bytes: r.get(2)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };

        let mut where_parts: Vec<String> = Vec::new();
        let mut binds: Vec<Value> = Vec::new();

        if let Some(st) = status_filter.filter(|s| !s.is_empty() && *s != "all") {
            let idx = binds.len() + 1;
            where_parts.push(format!("status = ?{idx}"));
            binds.push(Value::Text(st.to_string()));
        }

        if let Some(q) = search_filter.map(str::trim).filter(|s| !s.is_empty()) {
            let idx = binds.len() + 1;
            let pat = format!("%{}%", escape_like(q));
            where_parts.push(format!(
                "(path LIKE ?{idx} ESCAPE '^' OR reason LIKE ?{idx} ESCAPE '^' OR ext LIKE ?{idx} ESCAPE '^')"
            ));
            binds.push(Value::Text(pat));
        }

        let where_sql = if where_parts.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", where_parts.join(" AND "))
        };
        let lim_idx = binds.len() + 1;
        binds.push(Value::Integer(limit.clamp(1, 2000) as i64));

        let sql = format!(
            "SELECT path, name, ext, category, size, last_modify, ocr_used, status, reason, updated_at
             FROM file_audit
             {where_sql}
             ORDER BY CASE status WHEN 'error' THEN 0 WHEN 'skipped' THEN 1 ELSE 2 END, updated_at DESC
             LIMIT ?{lim_idx}"
        );

        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(binds.iter()), |r| {
                Ok(FileAuditEntry {
                    path: r.get(0)?,
                    name: r.get(1)?,
                    ext: r.get(2)?,
                    category: r.get(3)?,
                    size: r.get::<_, i64>(4)?.max(0) as u64,
                    last_modify: r.get(5)?,
                    ocr_used: r.get::<_, i64>(6)? != 0,
                    status: r.get(7)?,
                    reason: r.get(8)?,
                    updated_at: r.get(9)?,
                })
            })
            .map_err(|e| e.to_string())?;

        Ok(IndexStatsReport {
            total_audited,
            indexed_count,
            skipped_count,
            error_count,
            total_indexed_bytes,
            reason_counts,
            category_counts,
            entries: rows.filter_map(Result::ok).collect(),
        })
    }

    pub fn search(&self, req: &SearchRequest) -> Result<SearchResponse, String> {
        if !req.name_only && !req.use_regex {
            if let Some((kind, extra_terms)) = parse_smart_query(&req.query) {
                return self.search_smart_pattern(req, kind, &extra_terms);
            }
        }
        if req.use_regex {
            return self.search_regex(req);
        }
        if req.name_only {
            return self.search_name_only(req);
        }

        let started = Instant::now();
        let session_id = req
            .session_id
            .clone()
            .unwrap_or_else(|| "default".to_string());
        let request_id = req.request_id.unwrap_or(1);

        let mode = req.search_mode.as_deref().unwrap_or("exact_first");
        let can_broad_expand = !req.query.contains('*')
            && !req.query.contains('"')
            && !req.query.contains("NEAR/")
            && !req.query.contains('!')
            && !req.query.contains("---");

        if mode == "broad" && can_broad_expand {
            if let Ok(prefix_compiled) = compile_comprehensive_prefix_query(&req.query) {
                let mut broad = self.run_fts_compiled(req, prefix_compiled, started, false)?;
                broad.fts_query = format!("[Geniş] {}", broad.fts_query);
                return Ok(broad);
            }
        }

        let compiled = match compile_mimoscan_query(&req.query) {
            Ok(c) => c,
            Err(err) => {
                return Ok(SearchResponse {
                    session_id,
                    request_id,
                    total_hits: 0,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    records: Vec::new(),
                    fts_query: String::new(),
                    parsed_terms: Vec::new(),
                    query_error: Some(err),
                    cancelled: false,
                    category_counts: HashMap::new(),
                });
            }
        };

        let mut exact_resp = self.run_fts_compiled(req, compiled.clone(), started, true)?;
        if mode == "exact_only"
            || exact_resp.query_error.is_some()
            || compiled.exclude_fts_match.is_some()
            || !can_broad_expand
        {
            return Ok(exact_resp);
        }

        // Default "exact_first": exact matches (incl. adjacent order-insensitive Excel/CSV terms) ALWAYS rank first,
        // while prefix/partial matches (e.g. DEMİRCİOĞLU for demirci*) append cleanly below them!
        if req.offset == 0
            && exact_resp.records.len() < req.limit
            && req.query.trim().chars().count() >= 2
        {
            if let Ok(prefix_compiled) = compile_comprehensive_prefix_query(&req.query) {
                if prefix_compiled.fts_match != compiled.fts_match {
                    let mut broad_req = req.clone();
                    broad_req.offset = 0;
                    broad_req.limit = req.limit.clamp(50, 120);
                    broad_req.record_history = false;

                    if let Ok(broad_resp) =
                        self.run_fts_compiled(&broad_req, prefix_compiled, started, false)
                    {
                        if broad_resp.total_hits > exact_resp.total_hits {
                            let existing_fids: std::collections::HashSet<String> =
                                exact_resp.records.iter().map(|r| r.fid.clone()).collect();
                            let extra: Vec<SearchResultRecord> = broad_resp
                                .records
                                .into_iter()
                                .filter(|r| !existing_fids.contains(&r.fid))
                                .map(|mut r| {
                                    r.exact_match = false;
                                    r
                                })
                                .collect();

                            let extra_total =
                                broad_resp.total_hits.saturating_sub(exact_resp.total_hits);
                            for (cat, cnt) in broad_resp.category_counts {
                                let cur = exact_resp.category_counts.entry(cat).or_insert(0);
                                if cnt > *cur {
                                    *cur = cnt;
                                }
                            }

                            if exact_resp.records.len() < req.limit {
                                let room = req.limit - exact_resp.records.len();
                                exact_resp.records.extend(extra.into_iter().take(room));
                            }
                            exact_resp.total_hits += extra_total;
                            if extra_total > 0 {
                                exact_resp.fts_query =
                                    format!("{} + [Benzer/Ön-ek]", exact_resp.fts_query);
                            }
                        }
                    }
                }
            }
        }
        Ok(exact_resp)
    }

    fn run_fts_compiled(
        &self,
        req: &SearchRequest,
        compiled: crate::query::CompiledQuery,
        started: Instant,
        mark_exact: bool,
    ) -> Result<SearchResponse, String> {
        let session_id = req
            .session_id
            .clone()
            .unwrap_or_else(|| "default".to_string());
        let request_id = req.request_id.unwrap_or(1);

        let mut base_clauses = Vec::new();
        let mut base_binds: Vec<Value> = Vec::new();

        if let Some(ref fts) = compiled.fts_match {
            base_clauses.push("files_dic MATCH ?1".to_string());
            base_binds.push(Value::Text(fts.clone()));
        } else {
            base_clauses.push("1=1".to_string());
        }

        if let Some(ref ex_fts) = compiled.exclude_fts_match {
            let idx = base_binds.len() + 1;
            base_clauses.push(format!(
                "f.fid NOT IN (SELECT rowid FROM files_dic WHERE files_dic MATCH ?{idx})"
            ));
            base_binds.push(Value::Text(ex_fts.clone()));
        }

        for nf in &compiled.name_filters {
            let idx = base_binds.len() + 1;
            base_clauses.push(format!("f.name LIKE ?{idx} ESCAPE '^'"));
            base_binds.push(Value::Text(format!("%{}%", escape_like(nf))));
        }
        for pf in &compiled.path_filters {
            let idx = base_binds.len() + 1;
            base_clauses.push(format!("f.path LIKE ?{idx} ESCAPE '^'"));
            base_binds.push(Value::Text(format!("%{}%", escape_like(pf))));
        }

        append_metadata_filters(req, &mut base_clauses, &mut base_binds);

        let base_where_sql = base_clauses.join(" AND ");
        let join_sql = if compiled.fts_match.is_some() {
            "FROM files_dic JOIN files f ON f.fid = files_dic.rowid"
        } else {
            "FROM files f"
        };

        let run_res = self.with_read_conn(|conn| {
            let mut category_counts: HashMap<String, usize> = HashMap::new();
            let cat_count_sql =
                format!("SELECT f.category, COUNT(*) {join_sql} WHERE {base_where_sql} GROUP BY f.category");
            match conn.prepare(&cat_count_sql) {
                Ok(mut stmt) => {
                    if let Ok(rows) =
                        stmt.query_map(rusqlite::params_from_iter(base_binds.iter()), |r| {
                            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                        })
                    {
                        for item in rows.flatten() {
                            category_counts.insert(item.0, item.1.max(0) as usize);
                        }
                    }
                }
                Err(e) => return Err(format!("QUERY_PARSE_ERR:{e}")),
            }

            let mut where_clauses = base_clauses.clone();
            let mut bind_values = base_binds.clone();
            append_category_filter(req, &mut where_clauses, &mut bind_values);

            let where_sql = where_clauses.join(" AND ");
            let has_fts = compiled.fts_match.is_some();
            let order_sql = resolve_order_sql(req.sort_by.as_deref(), has_fts);

            let limit = req.limit.clamp(1, 500) as i64;
            let offset = req.offset as i64;
            let limit_idx = bind_values.len() + 1;
            let offset_idx = bind_values.len() + 2;

            let (bm25_col, snippet_col, raw_col, raw_join) = if has_fts {
                (
                    "bm25(files_dic) AS raw_bm25".to_string(),
                    format!("snippet(files_dic, 0, '{MARK_START}', '{MARK_END}', ' … ', 24) AS norm_snippet"),
                    format!("CASE WHEN f.size <= {LARGE_BLOB_SNIPPET_SKIP_BYTES} THEN r.txt_zstd ELSE NULL END"),
                    "FROM files_dic JOIN files f ON f.fid = files_dic.rowid LEFT JOIN files_raw r ON r.fid = f.fid",
                )
            } else {
                (
                    "-1.0 AS raw_bm25".to_string(),
                    "'' AS norm_snippet".to_string(),
                    format!("CASE WHEN f.size <= {LARGE_BLOB_SNIPPET_SKIP_BYTES} THEN r.txt_zstd ELSE NULL END"),
                    "FROM files f LEFT JOIN files_raw r ON r.fid = f.fid",
                )
            };

            let search_sql = format!(
                "SELECT
                    f.fid,
                    f.last_modify,
                    f.size,
                    f.path,
                    {bm25_col},
                    {snippet_col},
                    {raw_col},
                    f.name,
                    f.dir,
                    f.ext,
                    f.category,
                    f.line_count,
                    f.created_at
                 {raw_join}
                 WHERE {where_sql}
                 ORDER BY {order_sql}
                 LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
            );

            let mut query_params = bind_values;
            query_params.push(Value::Integer(limit));
            query_params.push(Value::Integer(offset));

            let mut stmt = conn.prepare(&search_sql).map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(query_params.iter()), |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, f64>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, Option<Vec<u8>>>(6)?,
                        row.get::<_, String>(7)?,
                        row.get::<_, String>(8)?,
                        row.get::<_, String>(9)?,
                        row.get::<_, String>(10)?,
                        row.get::<_, i64>(11)?,
                        row.get::<_, i64>(12)?,
                    ))
                })
                .map_err(|e| e.to_string())?;

            let mut records = Vec::new();
            for (row_idx, r) in rows.enumerate() {
                let (
                    fid,
                    last_modify,
                    size,
                    file,
                    raw_bm25,
                    norm_snippet,
                    zstd_blob,
                    name,
                    dir,
                    ext,
                    category,
                    line_count,
                    created_at_db,
                ) = r.map_err(|e| e.to_string())?;

                let mut adjacent_hit = false;
                let (snipset, selection) = if row_idx < 35 {
                    if let Some(blob) = zstd_blob {
                        let txt = decompress_zstd_prefix(&blob, 48 * 1024);
                        if compiled.positive_terms.len() >= 2 {
                            adjacent_hit =
                                has_adjacent_pair_order_insensitive(&txt, &compiled.positive_terms);
                        }
                        if compiled.positive_terms.is_empty() {
                            let preview: String =
                                txt.chars().take(180).collect::<String>().replace('\n', "  ");
                            (preview, Vec::new())
                        } else if let Some(built) =
                            build_folded_snippet(&txt, &compiled.positive_terms)
                        {
                            built
                        } else {
                            parse_marked_snippet(&norm_snippet)
                        }
                    } else {
                        let parsed = parse_marked_snippet(&norm_snippet);
                        if compiled.positive_terms.len() >= 2 {
                            adjacent_hit = has_adjacent_pair_order_insensitive(
                                &parsed.0,
                                &compiled.positive_terms,
                            );
                        }
                        parsed
                    }
                } else {
                    parse_marked_snippet(&norm_snippet)
                };

                let name_folded = normalize_turkish_fold(&name);
                let name_boost = if compiled
                    .positive_terms
                    .iter()
                    .any(|t| name_folded.contains(&normalize_turkish_fold(t)))
                {
                    5.0
                } else {
                    0.0
                };
                let adj_boost = if adjacent_hit { 500.0 } else { 0.0 };
                let exact_boost = if mark_exact { 100.0 } else { 0.0 };
                let score = ((((-raw_bm25).max(0.01) * 10.0)
                    + name_boost
                    + adj_boost
                    + exact_boost)
                    * 100.0)
                    .round()
                    / 100.0;

                records.push(SearchResultRecord {
                    fid: fid.to_string(),
                    last_modify,
                    created_at: resolve_created_at(created_at_db, &file),
                    size: size.max(0) as u64,
                    file,
                    score,
                    snipset,
                    selection,
                    name,
                    dir,
                    ext,
                    category,
                    line_count: line_count.max(0) as usize,
                    exact_match: mark_exact,
                    index_id: None,
                    index_name: None,
                });
            }
            Ok((category_counts, records))
        });

        let (category_counts, mut records) = match run_res {
            Ok(pair) => pair,
            Err(e) => {
                if let Some(msg) = e.strip_prefix("QUERY_PARSE_ERR:") {
                    return Ok(SearchResponse {
                        session_id,
                        request_id,
                        total_hits: 0,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        records: Vec::new(),
                        fts_query: compiled.fts_match.unwrap_or_default(),
                        parsed_terms: compiled.positive_terms,
                        query_error: Some(format!(
                            "Sorgu sözdizimi SQLite FTS5 ile ayrıştırılamadı: {msg}"
                        )),
                        cancelled: false,
                        category_counts: HashMap::new(),
                    });
                }
                return Err(e);
            }
        };

        let total_hits: usize = match req
            .file_category
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "all")
        {
            Some("office_pdf") => {
                category_counts.get("office").copied().unwrap_or(0)
                    + category_counts.get("pdf").copied().unwrap_or(0)
            }
            Some("ebook_mindmap") => {
                category_counts.get("ebook").copied().unwrap_or(0)
                    + category_counts.get("mindmap").copied().unwrap_or(0)
                    + category_counts.get("email").copied().unwrap_or(0)
            }
            Some(other) => category_counts.get(other).copied().unwrap_or(0),
            None => category_counts.values().sum(),
        };

        if matches!(req.sort_by.as_deref(), None | Some("score_desc") | Some("")) {
            records.sort_by(|a, b| {
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }

        if req.record_history {
            self.record_history_nonblocking(&req.query);
        }

        let display_query = compiled.fts_match.unwrap_or_else(|| {
            let mut p = Vec::new();
            if let Some(ref ex) = compiled.exclude_fts_match {
                p.push(format!("NOT ({ex})"));
            }
            for n in &compiled.name_filters {
                p.push(format!("name:{n}"));
            }
            for pt in &compiled.path_filters {
                p.push(format!("path:{pt}"));
            }
            p.join(" & ")
        });

        Ok(SearchResponse {
            session_id,
            request_id,
            total_hits,
            elapsed_ms: started.elapsed().as_millis() as u64,
            records,
            fts_query: display_query,
            parsed_terms: compiled.positive_terms,
            query_error: None,
            cancelled: false,
            category_counts,
        })
    }

    fn search_name_only(&self, req: &SearchRequest) -> Result<SearchResponse, String> {
        let started = Instant::now();
        let session_id = req
            .session_id
            .clone()
            .unwrap_or_else(|| "default".to_string());
        let request_id = req.request_id.unwrap_or(1);
        let q = req.query.trim();
        if q.is_empty() {
            return Ok(SearchResponse {
                session_id,
                request_id,
                total_hits: 0,
                elapsed_ms: 0,
                records: Vec::new(),
                fts_query: String::new(),
                parsed_terms: Vec::new(),
                query_error: Some("Arama sorgusu boş olamaz.".to_string()),
                cancelled: false,
                category_counts: HashMap::new(),
            });
        }

        let pat = format!("%{}%", escape_like(q));
        let mut base_clauses =
            vec!["(f.name LIKE ?1 ESCAPE '^' OR f.path LIKE ?1 ESCAPE '^')".to_string()];
        let mut base_binds = vec![Value::Text(pat)];
        append_metadata_filters(req, &mut base_clauses, &mut base_binds);

        let base_where_sql = base_clauses.join(" AND ");
        let (category_counts, total_hits, records) = self.with_read_conn(|conn| {
            let mut category_counts: HashMap<String, usize> = HashMap::new();
            let cat_sql = format!(
                "SELECT f.category, COUNT(*) FROM files f WHERE {base_where_sql} GROUP BY f.category"
            );
            if let Ok(mut stmt) = conn.prepare(&cat_sql) {
                if let Ok(rows) = stmt.query_map(rusqlite::params_from_iter(base_binds.iter()), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                }) {
                    for item in rows.flatten() {
                        category_counts.insert(item.0, item.1.max(0) as usize);
                    }
                }
            }

            let mut where_clauses = base_clauses.clone();
            let mut bind_values = base_binds.clone();
            append_category_filter(req, &mut where_clauses, &mut bind_values);
            let where_sql = where_clauses.join(" AND ");
            let order_sql = resolve_order_sql(req.sort_by.as_deref(), false);

            let total_hits: usize = match req
                .file_category
                .as_deref()
                .filter(|s| !s.is_empty() && *s != "all")
            {
                Some("office_pdf") => {
                    category_counts.get("office").copied().unwrap_or(0)
                        + category_counts.get("pdf").copied().unwrap_or(0)
                }
                Some("ebook_mindmap") => {
                    category_counts.get("ebook").copied().unwrap_or(0)
                        + category_counts.get("mindmap").copied().unwrap_or(0)
                        + category_counts.get("email").copied().unwrap_or(0)
                }
                Some(other) => category_counts.get(other).copied().unwrap_or(0),
                None => category_counts.values().sum(),
            };

            let limit = req.limit.clamp(1, 500) as i64;
            let offset = req.offset as i64;
            let lim_idx = bind_values.len() + 1;
            let off_idx = bind_values.len() + 2;
            bind_values.push(Value::Integer(limit));
            bind_values.push(Value::Integer(offset));

            let sql = format!(
                "SELECT f.fid, f.last_modify, f.size, f.path, f.name, f.dir, f.ext, f.category, f.line_count, f.created_at
                 FROM files f
                 WHERE {where_sql}
                 ORDER BY {order_sql}
                 LIMIT ?{lim_idx} OFFSET ?{off_idx}"
            );

            let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(bind_values.iter()), |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, i64>(8)?,
                        r.get::<_, i64>(9)?,
                    ))
                })
                .map_err(|e| e.to_string())?;

            let mut records = Vec::new();
            for item in rows {
                let (fid, last_modify, size, file, name, dir, ext, category, line_count, created_at_db) =
                    item.map_err(|e| e.to_string())?;
                let selection = find_folded_selections_utf16(&file, &[q.to_string()]);
                records.push(SearchResultRecord {
                    fid: fid.to_string(),
                    last_modify,
                    created_at: resolve_created_at(created_at_db, &file),
                    size: size.max(0) as u64,
                    file: file.clone(),
                    score: 10.0,
                    snipset: file,
                    selection,
                    name,
                    dir,
                    ext,
                    category,
                    line_count: line_count.max(0) as usize,
                    exact_match: true,
                    index_id: None,
                    index_name: None,
                });
            }
            Ok((category_counts, total_hits, records))
        })?;

        if req.record_history {
            self.record_history_nonblocking(q);
        }

        Ok(SearchResponse {
            session_id,
            request_id,
            total_hits,
            elapsed_ms: started.elapsed().as_millis() as u64,
            records,
            fts_query: format!("NAME/PATH: {q}"),
            parsed_terms: vec![q.to_string()],
            query_error: None,
            cancelled: false,
            category_counts,
        })
    }

    fn search_regex(&self, req: &SearchRequest) -> Result<SearchResponse, String> {
        let started = Instant::now();
        let session_id = req
            .session_id
            .clone()
            .unwrap_or_else(|| "default".to_string());
        let request_id = req.request_id.unwrap_or(1);
        let pattern = req.query.trim();

        if pattern.is_empty() {
            return Ok(SearchResponse {
                session_id,
                request_id,
                total_hits: 0,
                elapsed_ms: 0,
                records: Vec::new(),
                fts_query: String::new(),
                parsed_terms: Vec::new(),
                query_error: Some("Regex deseni boş olamaz.".to_string()),
                cancelled: false,
                category_counts: HashMap::new(),
            });
        }

        let re = match RegexBuilder::new(pattern).case_insensitive(true).build() {
            Ok(r) => r,
            Err(e) => {
                return Ok(SearchResponse {
                    session_id,
                    request_id,
                    total_hits: 0,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    records: Vec::new(),
                    fts_query: format!("REGEX: /{pattern}/i"),
                    parsed_terms: Vec::new(),
                    query_error: Some(format!("Geçersiz Regex deseni: {e}")),
                    cancelled: false,
                    category_counts: HashMap::new(),
                });
            }
        };

        let mut base_clauses = vec!["1=1".to_string()];
        let mut base_binds: Vec<Value> = Vec::new();
        append_metadata_filters(req, &mut base_clauses, &mut base_binds);

        let where_sql = base_clauses.join(" AND ");
        let sql = format!(
            "SELECT f.fid, f.last_modify, f.size, f.path, f.name, f.dir, f.ext, f.category, f.line_count, f.created_at, r.txt_zstd
             FROM files f
             JOIN files_raw r ON r.fid = f.fid
             WHERE {where_sql}"
        );

        let epoch = self.search_epoch();
        let mut cancelled = false;
        let total_files: usize = self
            .with_read_conn(|conn| {
                let count_sql = format!(
                    "SELECT COUNT(*) FROM files f JOIN files_raw r ON r.fid = f.fid WHERE {where_sql}"
                );
                conn.query_row(
                    &count_sql,
                    rusqlite::params_from_iter(base_binds.iter()),
                    |r| r.get::<_, i64>(0),
                )
                .map_err(|e| e.to_string())
            })
            .map(|n| n.max(0) as usize)
            .unwrap_or(0);

        self.emit_search_progress(SearchProgressEvent {
            session_id: session_id.clone(),
            request_id,
            scanned: 0,
            total: total_files,
            matched: 0,
            cancelled: false,
            done: false,
        });

        let mut scanned = 0usize;
        let (category_counts, mut all_matched) = self.with_read_conn(|conn| {
            let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(base_binds.iter()), |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, String>(7)?,
                        row.get::<_, i64>(8)?,
                        row.get::<_, i64>(9)?,
                        row.get::<_, Vec<u8>>(10)?,
                    ))
                })
                .map_err(|e| e.to_string())?;

            let mut category_counts: HashMap<String, usize> = HashMap::new();
            let mut all_matched: Vec<SearchResultRecord> = Vec::new();
            let selected_cat = req
                .file_category
                .as_deref()
                .filter(|s| !s.is_empty() && *s != "all");

            for item in rows {
                if self.is_search_cancelled(epoch) {
                    cancelled = true;
                    break;
                }
                let (
                    fid,
                    last_modify,
                    size,
                    file,
                    name,
                    dir,
                    ext,
                    category,
                    line_count,
                    created_at_db,
                    zstd_blob,
                ) = item.map_err(|e| e.to_string())?;
                scanned += 1;

                let mut match_count = 0usize;
                let mut first_line: Option<(String, usize)> = None;
                let mut line_checks = 0usize;
                decode_zstd_lines_early(&zstd_blob, |_line_idx, line| {
                    line_checks += 1;
                    if line_checks.is_multiple_of(64) && self.is_search_cancelled(epoch) {
                        cancelled = true;
                        return false;
                    }
                    for m in re.find_iter(line) {
                        if first_line.is_none() {
                            first_line = Some((line.to_string(), m.start()));
                        }
                        match_count += 1;
                        if match_count >= 50 {
                            return false;
                        }
                    }
                    true
                });
                if cancelled {
                    break;
                }
                if scanned == 1 || scanned.is_multiple_of(8) || scanned == total_files {
                    self.emit_search_progress(SearchProgressEvent {
                        session_id: session_id.clone(),
                        request_id,
                        scanned,
                        total: total_files.max(scanned),
                        matched: all_matched.len(),
                        cancelled: false,
                        done: false,
                    });
                }
                if match_count == 0 {
                    continue;
                }

                *category_counts.entry(category.clone()).or_insert(0) += 1;

                if let Some(cat) = selected_cat {
                    let matches_cat = match cat {
                        "office_pdf" => category == "office" || category == "pdf",
                        "ebook_mindmap" => {
                            category == "ebook" || category == "mindmap" || category == "email"
                        }
                        other => category == other,
                    };
                    if !matches_cat {
                        continue;
                    }
                }

                let (snipset, selection) = if let Some((line_txt, b_start)) = first_line {
                    build_regex_snippet(&line_txt, &re, b_start)
                } else {
                    (String::new(), Vec::new())
                };

                all_matched.push(SearchResultRecord {
                    fid: fid.to_string(),
                    last_modify,
                    created_at: resolve_created_at(created_at_db, &file),
                    size: size.max(0) as u64,
                    file,
                    score: (match_count as f64) * 10.0,
                    snipset,
                    selection,
                    name,
                    dir,
                    ext,
                    category,
                    line_count: line_count.max(0) as usize,
                    exact_match: true,
                    index_id: None,
                    index_name: None,
                });
            }
            Ok((category_counts, all_matched))
        })?;

        self.emit_search_progress(SearchProgressEvent {
            session_id: session_id.clone(),
            request_id,
            scanned,
            total: total_files.max(scanned),
            matched: all_matched.len(),
            cancelled,
            done: true,
        });

        #[allow(clippy::unnecessary_sort_by)]
        match req.sort_by.as_deref() {
            Some("mtime_desc") => all_matched.sort_by(|a, b| b.last_modify.cmp(&a.last_modify)),
            Some("mtime_asc") => all_matched.sort_by(|a, b| a.last_modify.cmp(&b.last_modify)),
            Some("size_desc") => all_matched.sort_by(|a, b| b.size.cmp(&a.size)),
            Some("size_asc") => all_matched.sort_by(|a, b| a.size.cmp(&b.size)),
            Some("name_asc") => {
                all_matched.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            }
            Some("name_desc") => {
                all_matched.sort_by(|a, b| b.name.to_lowercase().cmp(&a.name.to_lowercase()))
            }
            Some("ext_asc") => all_matched.sort_by(|a, b| a.ext.cmp(&b.ext)),
            Some("ext_desc") => all_matched.sort_by(|a, b| b.ext.cmp(&a.ext)),
            Some("path_asc") => all_matched.sort_by(|a, b| a.dir.cmp(&b.dir)),
            Some("path_desc") => all_matched.sort_by(|a, b| b.dir.cmp(&a.dir)),
            _ => all_matched.sort_by(|a, b| {
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| b.last_modify.cmp(&a.last_modify))
            }),
        }

        let total_hits = all_matched.len();
        let limit = req.limit.clamp(1, 500);
        let offset = req.offset.min(total_hits);
        let records = all_matched.into_iter().skip(offset).take(limit).collect();

        if req.record_history {
            self.record_history_nonblocking(pattern);
        }

        Ok(SearchResponse {
            session_id,
            request_id,
            total_hits,
            elapsed_ms: started.elapsed().as_millis() as u64,
            records,
            fts_query: format!("REGEX: /{pattern}/i"),
            parsed_terms: vec![pattern.to_string()],
            query_error: None,
            cancelled,
            category_counts,
        })
    }

    fn search_smart_pattern(
        &self,
        req: &SearchRequest,
        kind: SmartPatternKind,
        extra_terms: &[String],
    ) -> Result<SearchResponse, String> {
        let started = Instant::now();
        let session_id = req
            .session_id
            .clone()
            .unwrap_or_else(|| "default".to_string());
        let request_id = req.request_id.unwrap_or(1);

        let mut base_clauses = vec!["1=1".to_string()];
        let mut base_binds: Vec<Value> = Vec::new();
        append_metadata_filters(req, &mut base_clauses, &mut base_binds);

        if !extra_terms.is_empty() {
            let safe_query = extra_terms.join(" ");
            if let Ok(c) = compile_mimoscan_query(&safe_query) {
                if let Some(ref fts) = c.fts_match {
                    let idx = base_binds.len() + 1;
                    base_clauses.push(format!(
                        "f.fid IN (SELECT rowid FROM files_dic WHERE files_dic MATCH ?{idx})"
                    ));
                    base_binds.push(Value::Text(fts.clone()));
                }
            }
        }

        let where_sql = base_clauses.join(" AND ");
        let sql = format!(
            "SELECT f.fid, f.last_modify, f.size, f.path, f.name, f.dir, f.ext, f.category, f.line_count, f.created_at, r.txt_zstd
             FROM files f
             JOIN files_raw r ON r.fid = f.fid
             WHERE {where_sql}"
        );

        let folded_extra: Vec<String> = extra_terms
            .iter()
            .map(|t| normalize_turkish_fold(t))
            .filter(|t| !t.is_empty())
            .collect();

        let selected_cat = req
            .file_category
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "all");

        let (category_counts, mut all_matched) = self.with_read_conn(|conn| {
            let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(base_binds.iter()), |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, String>(7)?,
                        row.get::<_, i64>(8)?,
                        row.get::<_, i64>(9)?,
                        row.get::<_, Vec<u8>>(10)?,
                    ))
                })
                .map_err(|e| e.to_string())?;

            let mut category_counts: HashMap<String, usize> = HashMap::new();
            let mut all_matched: Vec<SearchResultRecord> = Vec::new();

            for item in rows {
                let (
                    fid,
                    last_modify,
                    size,
                    file,
                    name,
                    dir,
                    ext,
                    category,
                    line_count,
                    created_at_db,
                    zstd_blob,
                ) = item.map_err(|e| e.to_string())?;

                let txt = decompress_zstd(&zstd_blob);
                if !folded_extra.is_empty() {
                    let folded_doc = normalize_turkish_fold(&format!("{name}\n{txt}"));
                    if !folded_extra.iter().all(|et| folded_doc.contains(et)) {
                        continue;
                    }
                }

                let mut match_count = 0usize;
                let mut first_line: Option<(String, usize, usize)> = None;
                for line in txt.lines() {
                    let hits = find_smart_matches_in_line(line, kind);
                    if !hits.is_empty() {
                        if first_line.is_none() {
                            first_line = Some((line.to_string(), hits[0].0, hits[0].1));
                        }
                        match_count += hits.len();
                        if match_count >= 50 {
                            break;
                        }
                    }
                }
                if match_count == 0 {
                    continue;
                }

                *category_counts.entry(category.clone()).or_insert(0) += 1;
                if let Some(cat) = selected_cat {
                    let matches_cat = match cat {
                        "office_pdf" => category == "office" || category == "pdf",
                        "ebook_mindmap" => {
                            category == "ebook" || category == "mindmap" || category == "email"
                        }
                        other => category == other,
                    };
                    if !matches_cat {
                        continue;
                    }
                }

                let (snipset, selection) = if let Some((line_txt, b_start, b_end)) = first_line {
                    build_smart_snippet(&line_txt, kind, b_start, b_end)
                } else {
                    (String::new(), Vec::new())
                };

                all_matched.push(SearchResultRecord {
                    fid: fid.to_string(),
                    last_modify,
                    created_at: resolve_created_at(created_at_db, &file),
                    size: size.max(0) as u64,
                    file,
                    score: (match_count as f64) * 15.0,
                    snipset,
                    selection,
                    name,
                    dir,
                    ext,
                    category,
                    line_count: line_count.max(0) as usize,
                    exact_match: true,
                    index_id: None,
                    index_name: None,
                });
            }
            Ok((category_counts, all_matched))
        })?;

        #[allow(clippy::unnecessary_sort_by)]
        match req.sort_by.as_deref() {
            Some("mtime_desc") => all_matched.sort_by(|a, b| b.last_modify.cmp(&a.last_modify)),
            Some("mtime_asc") => all_matched.sort_by(|a, b| a.last_modify.cmp(&b.last_modify)),
            Some("size_desc") => all_matched.sort_by(|a, b| b.size.cmp(&a.size)),
            Some("size_asc") => all_matched.sort_by(|a, b| a.size.cmp(&b.size)),
            Some("name_asc") => {
                all_matched.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            }
            Some("name_desc") => {
                all_matched.sort_by(|a, b| b.name.to_lowercase().cmp(&a.name.to_lowercase()))
            }
            Some("ext_asc") => all_matched.sort_by(|a, b| a.ext.cmp(&b.ext)),
            Some("ext_desc") => all_matched.sort_by(|a, b| b.ext.cmp(&a.ext)),
            Some("path_asc") => all_matched.sort_by(|a, b| a.dir.cmp(&b.dir)),
            Some("path_desc") => all_matched.sort_by(|a, b| b.dir.cmp(&a.dir)),
            _ => all_matched.sort_by(|a, b| {
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| b.last_modify.cmp(&a.last_modify))
            }),
        }

        let total_hits = all_matched.len();
        let limit = req.limit.clamp(1, 500);
        let offset = req.offset.min(total_hits);
        let records = all_matched.into_iter().skip(offset).take(limit).collect();

        if req.record_history {
            self.record_history_nonblocking(&req.query);
        }

        let mut terms = vec![kind.token().to_string()];
        terms.extend(extra_terms.iter().cloned());

        Ok(SearchResponse {
            session_id,
            request_id,
            total_hits,
            elapsed_ms: started.elapsed().as_millis() as u64,
            records,
            fts_query: format!("AKILLI: {} ({})", kind.token(), kind.display_label()),
            parsed_terms: terms,
            query_error: None,
            cancelled: false,
            category_counts,
        })
    }

    pub fn get_fragments(
        &self,
        fid_str: &str,
        query: &str,
        max_hits: usize,
        use_regex: bool,
    ) -> Result<GetFragmentResponse, String> {
        let fid: i64 = fid_str
            .trim()
            .parse()
            .map_err(|_| format!("Geçersiz fid: {fid_str}"))?;

        let (file, zstd_blob): (String, Vec<u8>) = self.with_read_conn(|conn| {
            conn.query_row(
                "SELECT f.path, r.txt_zstd
                 FROM files f
                 JOIN files_raw r ON r.fid = f.fid
                 WHERE f.fid = ?1",
                params![fid],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|e| format!("Belge bulunamadı (fid={fid}): {e}"))
        })?;

        let (hits, total_hits) = if !use_regex {
            if let Some((kind, _)) = parse_smart_query(query) {
                scan_zstd_fragments_smart(&zstd_blob, kind, max_hits)
            } else {
                let terms = match compile_mimoscan_query(query) {
                    Ok(c) => c.positive_terms,
                    Err(_) => query
                        .split_whitespace()
                        .map(|s| s.trim_matches('"').to_string())
                        .filter(|s| !s.is_empty())
                        .collect(),
                };
                scan_zstd_fragments(&zstd_blob, &terms, max_hits)
            }
        } else if let Ok(re) = RegexBuilder::new(query.trim())
            .case_insensitive(true)
            .build()
        {
            scan_zstd_fragments_regex(&zstd_blob, &re, max_hits)
        } else {
            (Vec::new(), 0)
        };

        Ok(GetFragmentResponse {
            fid: fid.to_string(),
            file,
            hits,
            total_hits,
        })
    }

    pub fn get_raw_text_by_fid(&self, fid_str: &str) -> Result<RawTextResponse, String> {
        let fid: i64 = fid_str
            .trim()
            .parse()
            .map_err(|_| format!("Geçersiz fid: {fid_str}"))?;

        let (file, last_modify, size, ext, encoding, line_count, zstd_blob): (
            String,
            i64,
            i64,
            String,
            String,
            i64,
            Vec<u8>,
        ) = self.with_read_conn(|conn| {
            conn.query_row(
                "SELECT f.path, f.last_modify, f.size, f.ext, f.encoding, f.line_count, r.txt_zstd
                 FROM files f
                 JOIN files_raw r ON r.fid = f.fid
                 WHERE f.fid = ?1",
                params![fid],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .map_err(|e| format!("Belge bulunamadı (fid={fid}): {e}"))
        })?;

        let mut text = String::new();
        let mut char_acc = 0usize;
        let mut truncated = false;
        decode_zstd_lines_early(&zstd_blob, |idx, line| {
            let line_chars = line.chars().count();
            if char_acc > MAX_PREVIEW_CHARS {
                truncated = true;
                return false;
            }
            if idx > 0 {
                text.push('\n');
                char_acc += 1;
            }
            if char_acc + line_chars > MAX_PREVIEW_CHARS {
                let remaining = MAX_PREVIEW_CHARS.saturating_sub(char_acc);
                for ch in line.chars().take(remaining) {
                    text.push(ch);
                }
                char_acc = MAX_PREVIEW_CHARS + 1;
                truncated = true;
                return false;
            }
            text.push_str(line);
            char_acc += line_chars;
            true
        });

        Ok(RawTextResponse {
            fid: fid.to_string(),
            file,
            last_modify,
            size: size.max(0) as u64,
            ext,
            encoding,
            line_count: line_count.max(1) as usize,
            text,
            truncated,
            from_index: true,
        })
    }

    pub fn get_text_window(
        &self,
        fid_str: &str,
        start_line: usize,
        line_count: usize,
    ) -> Result<TextWindowResponse, String> {
        let fid: i64 = fid_str
            .trim()
            .parse()
            .map_err(|_| format!("Geçersiz fid: {fid_str}"))?;

        let (total_lines_db, zstd_blob): (i64, Vec<u8>) = {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            conn.query_row(
                "SELECT f.line_count, r.txt_zstd
                 FROM files f
                 JOIN files_raw r ON r.fid = f.fid
                 WHERE f.fid = ?1",
                params![fid],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|e| format!("Belge bulunamadı (fid={fid}): {e}"))?
        };

        let start = start_line.max(1);
        let max_lines = line_count.clamp(10, 500);
        let end_target = start + max_lines - 1;
        let mut collected = Vec::with_capacity(max_lines);

        decode_zstd_lines_early(&zstd_blob, |idx0, line| {
            let line_no = idx0 + 1;
            if line_no < start {
                return true;
            }
            if line_no > end_target {
                return false;
            }
            collected.push(line.to_string());
            true
        });

        let actual_end = if collected.is_empty() {
            start
        } else {
            start + collected.len() - 1
        };

        Ok(TextWindowResponse {
            fid: fid.to_string(),
            start_line: start,
            end_line: actual_end,
            total_lines: total_lines_db.max(1) as usize,
            lines: collected,
        })
    }

    pub fn export_matching_snippets_text(
        &self,
        fids: &[String],
        query: &str,
        use_regex: bool,
    ) -> Result<String, String> {
        let mut out = format!(
            "MimoScan Matching Snippets Report for '{}'\nFiles: {}\n========================================\n\n",
            query,
            fids.len()
        );
        for fid in fids {
            if let Ok(resp) = self.get_fragments(fid, query, 200, use_regex) {
                out.push_str(&format!(
                    "--- [fid:{}] {} ({} eşleşme) ---\n",
                    resp.fid, resp.file, resp.total_hits
                ));
                for h in &resp.hits {
                    out.push_str(&format!("  L{}: {}\n", h.line_number, h.snippet));
                }
                out.push('\n');
            }
        }
        Ok(out)
    }

    pub fn get_search_suggestions(
        &self,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<SearchSuggestion>, String> {
        let q = prefix.trim();
        let q_lower = q.to_lowercase();
        let lim = limit.clamp(1, 30);
        let mut out: Vec<SearchSuggestion> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let push = |out: &mut Vec<SearchSuggestion>,
                    seen: &mut std::collections::HashSet<String>,
                    text: String,
                    kind: &str,
                    detail: Option<String>| {
            let text = text.trim().to_string();
            if text.is_empty() || !seen.insert(text.to_lowercase()) {
                return;
            }
            out.push(SearchSuggestion {
                text,
                kind: kind.to_string(),
                detail,
            });
        };

        const SMART: &[(&str, &str)] = &[
            ("@tc", "T.C. Kimlik No"),
            ("@tel", "Telefon"),
            ("@mail", "E-Posta"),
            ("@iban", "IBAN"),
            ("@vkn", "Vergi No"),
            ("@tarih", "Tarih"),
            ("@tutar", "Tutar"),
            ("@url", "Web Bağlantısı"),
            ("@plaka", "Plaka"),
            ("@ip", "IP Adresi"),
        ];
        if q.is_empty() || q_lower.starts_with('@') {
            for (token, desc) in SMART {
                if q.is_empty()
                    || token.starts_with(&q_lower)
                    || desc.to_lowercase().contains(&q_lower)
                {
                    push(
                        &mut out,
                        &mut seen,
                        (*token).to_string(),
                        "smart",
                        Some((*desc).to_string()),
                    );
                }
            }
        }

        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let like = format!("%{}%", escape_like(q));
        let start = format!("{}%", escape_like(q));

        // Son aramalar
        if let Ok(mut stmt) = conn.prepare(
            "SELECT query FROM search_history
             WHERE query LIKE ?1 ESCAPE '^'
             ORDER BY CASE WHEN query LIKE ?2 ESCAPE '^' THEN 0 ELSE 1 END, used_at DESC
             LIMIT ?3",
        ) {
            if let Ok(rows) =
                stmt.query_map(params![like, start, lim as i64], |r| r.get::<_, String>(0))
            {
                for item in rows.flatten() {
                    if out.len() >= lim {
                        break;
                    }
                    push(&mut out, &mut seen, item, "history", None);
                }
            }
        }

        // Kayıtlı aramalar
        if out.len() < lim {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT name, query FROM saved_searches
                 WHERE name LIKE ?1 ESCAPE '^' OR query LIKE ?1 ESCAPE '^'
                 ORDER BY created_at DESC LIMIT ?2",
            ) {
                if let Ok(rows) = stmt.query_map(params![like, lim as i64], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                }) {
                    for (name, query) in rows.flatten() {
                        if out.len() >= lim {
                            break;
                        }
                        push(
                            &mut out,
                            &mut seen,
                            query,
                            "saved",
                            Some(format!("★ {name}")),
                        );
                    }
                }
            }
        }

        // Son indekslenen dosya adları
        if out.len() < lim {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT name FROM files
                 WHERE name LIKE ?1 ESCAPE '^'
                 ORDER BY last_modify DESC LIMIT 20",
            ) {
                if let Ok(rows) = stmt.query_map(params![like], |r| r.get::<_, String>(0)) {
                    for name in rows.flatten() {
                        if out.len() >= lim {
                            break;
                        }
                        push(&mut out, &mut seen, name, "file", None);
                    }
                }
            }
        }

        drop(conn);
        out.truncate(lim);
        Ok(out)
    }

    pub fn get_search_history(&self, limit: usize) -> Result<Vec<SearchHistoryItem>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT query, used_at FROM search_history ORDER BY used_at DESC LIMIT ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(SearchHistoryItem {
                    query: r.get(0)?,
                    used_at: r.get(1)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn clear_search_history(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM search_history", [])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_saved_searches(&self) -> Result<Vec<SavedSearch>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, query, use_regex, name_only, file_category, extension,
                        size_preset, date_preset, filter_dir, sort_by, created_at
                 FROM saved_searches
                 ORDER BY created_at DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SavedSearch {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    query: r.get(2)?,
                    use_regex: r.get::<_, i64>(3)? != 0,
                    name_only: r.get::<_, i64>(4)? != 0,
                    file_category: r.get(5)?,
                    extension: r.get(6)?,
                    size_preset: r.get(7)?,
                    date_preset: r.get(8)?,
                    filter_dir: r.get(9)?,
                    sort_by: r.get(10)?,
                    created_at: r.get(11)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn save_search(&self, item: &SavedSearch) -> Result<SavedSearch, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = chrono::Utc::now().timestamp_millis();
        conn.execute(
            "INSERT INTO saved_searches(
                name, query, use_regex, name_only, file_category, extension,
                size_preset, date_preset, filter_dir, sort_by, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                item.name,
                item.query,
                if item.use_regex { 1 } else { 0 },
                if item.name_only { 1 } else { 0 },
                item.file_category,
                item.extension,
                item.size_preset,
                item.date_preset,
                item.filter_dir,
                item.sort_by,
                now
            ],
        )
        .map_err(|e| e.to_string())?;
        let id = conn.last_insert_rowid();
        Ok(SavedSearch {
            id,
            created_at: now,
            ..item.clone()
        })
    }

    pub fn delete_saved_search(&self, id: i64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM saved_searches WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn resolve_order_sql(sort_by: Option<&str>, has_fts: bool) -> &'static str {
    match sort_by {
        Some("mtime_desc") => {
            if has_fts {
                "f.last_modify DESC, bm25(files_dic) ASC"
            } else {
                "f.last_modify DESC"
            }
        }
        Some("mtime_asc") => {
            if has_fts {
                "f.last_modify ASC, bm25(files_dic) ASC"
            } else {
                "f.last_modify ASC"
            }
        }
        Some("size_desc") => {
            if has_fts {
                "f.size DESC, bm25(files_dic) ASC"
            } else {
                "f.size DESC"
            }
        }
        Some("size_asc") => {
            if has_fts {
                "f.size ASC, bm25(files_dic) ASC"
            } else {
                "f.size ASC"
            }
        }
        Some("name_asc") => "f.name COLLATE NOCASE ASC",
        Some("name_desc") => "f.name COLLATE NOCASE DESC",
        Some("ext_asc") => "f.ext COLLATE NOCASE ASC, f.name COLLATE NOCASE ASC",
        Some("ext_desc") => "f.ext COLLATE NOCASE DESC, f.name COLLATE NOCASE ASC",
        Some("path_asc") => "f.dir COLLATE NOCASE ASC, f.name COLLATE NOCASE ASC",
        Some("path_desc") => "f.dir COLLATE NOCASE DESC, f.name COLLATE NOCASE ASC",
        _ => {
            if has_fts {
                "bm25(files_dic) ASC, f.last_modify DESC"
            } else {
                "f.last_modify DESC"
            }
        }
    }
}

fn append_metadata_filters(
    req: &SearchRequest,
    where_clauses: &mut Vec<String>,
    bind_values: &mut Vec<Value>,
) {
    if let Some(ext) = req
        .extension
        .as_deref()
        .filter(|s| !s.is_empty() && *s != "all")
    {
        let clean_ext = ext.trim_start_matches('.').to_ascii_lowercase();
        let idx = bind_values.len() + 1;
        where_clauses.push(format!("LOWER(f.ext) = ?{idx}"));
        bind_values.push(Value::Text(clean_ext));
    }

    if let Some(size_preset) = req.size_preset.as_deref() {
        match size_preset {
            "tiny" => where_clauses.push("f.size < 102400".to_string()),
            "small" => where_clauses.push("f.size >= 102400 AND f.size < 1048576".to_string()),
            "medium" => where_clauses.push("f.size >= 1048576 AND f.size <= 10485760".to_string()),
            "large" => where_clauses.push("f.size > 10485760".to_string()),
            _ => {}
        }
    }

    if let Some(date_preset) = req.date_preset.as_deref() {
        if let Some(cutoff_ms) = date_preset_cutoff_ms(date_preset) {
            let idx = bind_values.len() + 1;
            where_clauses.push(format!("f.last_modify >= ?{idx}"));
            bind_values.push(Value::Integer(cutoff_ms));
        }
    }

    if let Some(filter_dir) = req
        .filter_dir
        .as_deref()
        .filter(|s| !s.is_empty() && *s != "*" && *s != "all")
    {
        let dirs: Vec<&str> = filter_dir
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !dirs.is_empty() {
            let mut or_parts = Vec::new();
            for d in dirs {
                let idx = bind_values.len() + 1;
                let prefix_like = format!("{}%", escape_like(&normalize_dir_prefix(d)));
                or_parts.push(format!("f.path LIKE ?{idx} ESCAPE '^'"));
                bind_values.push(Value::Text(prefix_like));
            }
            where_clauses.push(format!("({})", or_parts.join(" OR ")));
        }
    }
}

fn append_category_filter(
    req: &SearchRequest,
    where_clauses: &mut Vec<String>,
    bind_values: &mut Vec<Value>,
) {
    if let Some(cat) = req
        .file_category
        .as_deref()
        .filter(|s| !s.is_empty() && *s != "all")
    {
        match cat {
            "office_pdf" => where_clauses.push("f.category IN ('office', 'pdf')".to_string()),
            "ebook_mindmap" => {
                where_clauses.push("f.category IN ('ebook', 'mindmap', 'email')".to_string())
            }
            _ => {
                let idx = bind_values.len() + 1;
                where_clauses.push(format!("f.category = ?{idx}"));
                bind_values.push(Value::Text(cat.to_string()));
            }
        }
    }
}

pub fn normalize_root_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.len() == 3 && trimmed.ends_with(":\\") {
        trimmed.to_string()
    } else {
        trimmed.trim_end_matches(['\\', '/']).to_string()
    }
}

fn normalize_dir_prefix(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['\\', '/']);
    format!("{trimmed}\\")
}

fn escape_like(input: &str) -> String {
    input
        .replace('^', "^^")
        .replace('%', "^%")
        .replace('_', "^_")
}

fn date_preset_cutoff_ms(preset: &str) -> Option<i64> {
    let now = Local::now();
    let cutoff = match preset {
        "today" => now
            .date_naive()
            .and_hms_opt(0, 0, 0)
            .and_then(|dt| Local.from_local_datetime(&dt).single())?,
        "week" => now - Duration::days(7),
        "month" => now - Duration::days(30),
        "year" => now - Duration::days(365),
        _ => return None,
    };
    Some(cutoff.timestamp_millis())
}

fn parse_marked_snippet(raw: &str) -> (String, Vec<SelectionSpan>) {
    let mut clean = String::with_capacity(raw.len());
    let mut spans = Vec::new();
    let mut rest = raw;
    let mut utf16_pos = 0usize;

    while let Some(start_idx) = rest.find(MARK_START) {
        let before = &rest[..start_idx];
        clean.push_str(before);
        utf16_pos += before.encode_utf16().count();

        let after_start = &rest[start_idx + MARK_START.len()..];
        if let Some(end_idx) = after_start.find(MARK_END) {
            let matched = &after_start[..end_idx];
            let span_start = utf16_pos;
            clean.push_str(matched);
            let matched_u16 = matched.encode_utf16().count();
            utf16_pos += matched_u16;
            spans.push(SelectionSpan {
                start: span_start,
                end: utf16_pos,
                term: matched.to_string(),
            });
            rest = &after_start[end_idx + MARK_END.len()..];
        } else {
            clean.push_str(after_start);
            rest = "";
            break;
        }
    }
    clean.push_str(rest);
    (clean, spans)
}

fn build_regex_snippet(text: &str, re: &Regex, hit_byte: usize) -> (String, Vec<SelectionSpan>) {
    let center_u16 = text[..hit_byte.min(text.len())].encode_utf16().count();
    let total_u16 = text.encode_utf16().count();
    let win_start = center_u16.saturating_sub(70);
    let win_end = (center_u16 + 130).min(total_u16);
    let sliced = slice_utf16(text, win_start, win_end);
    let trimmed = sliced.trim().replace('\n', "  ");
    let prefix = if win_start > 0 { "… " } else { "" };
    let suffix = if win_end < total_u16 { " …" } else { "" };
    let snipset = format!("{prefix}{trimmed}{suffix}");

    let mut selection = Vec::new();
    for m in re.find_iter(&snipset) {
        if m.start() == m.end() {
            continue;
        }
        let u16_s = snipset[..m.start()].encode_utf16().count();
        let u16_len = snipset[m.start()..m.end()].encode_utf16().count();
        selection.push(SelectionSpan {
            start: u16_s,
            end: u16_s + u16_len,
            term: m.as_str().to_string(),
        });
    }
    (snipset, selection)
}

fn build_folded_snippet(text: &str, terms: &[String]) -> Option<(String, Vec<SelectionSpan>)> {
    if terms.is_empty() || text.is_empty() {
        return None;
    }
    let (folded, map) = fold_with_utf16_map(text);
    let folded_chars: Vec<char> = folded.chars().collect();
    if folded_chars.len() != map.len() {
        return None;
    }

    let mut first_u16_hit: Option<usize> = None;
    for t in terms {
        let needle = normalize_turkish_fold(t.trim());
        if needle.is_empty() {
            continue;
        }
        if let Some(byte_idx) = folded.find(&needle) {
            let char_idx = folded[..byte_idx].chars().count();
            if let Some(&(u16_start, _)) = map.get(char_idx) {
                first_u16_hit = Some(match first_u16_hit {
                    Some(prev) => prev.min(u16_start),
                    None => u16_start,
                });
            }
        }
    }

    let center_u16 = first_u16_hit?;
    let total_u16 = text.encode_utf16().count();
    let win_start = center_u16.saturating_sub(70);
    let win_end = (center_u16 + 130).min(total_u16);
    let sliced = slice_utf16(text, win_start, win_end);
    let trimmed_slice = sliced.trim().replace('\n', "  ");

    let prefix = if win_start > 0 { "… " } else { "" };
    let suffix = if win_end < total_u16 { " …" } else { "" };
    let snipset = format!("{prefix}{trimmed_slice}{suffix}");
    let selection = find_folded_selections_utf16(&snipset, terms);
    Some((snipset, selection))
}

fn find_folded_selections_utf16(text: &str, terms: &[String]) -> Vec<SelectionSpan> {
    let (folded, map) = fold_with_utf16_map(text);
    let mut spans = Vec::new();

    for t in terms {
        let needle = normalize_turkish_fold(t.trim());
        if needle.is_empty() {
            continue;
        }
        let needle_chars = needle.chars().count();
        let mut pos = 0usize;
        while let Some(rel) = folded[pos..].find(&needle) {
            let abs_byte_start = pos + rel;
            let abs_byte_end = abs_byte_start + needle.len();
            let char_start = folded[..abs_byte_start].chars().count();
            let char_end = char_start + needle_chars;

            if let (Some(&(u16_s, _)), Some(&(_, u16_e))) =
                (map.get(char_start), map.get(char_end.saturating_sub(1)))
            {
                spans.push(SelectionSpan {
                    start: u16_s,
                    end: u16_e,
                    term: slice_utf16(text, u16_s, u16_e),
                });
            }
            pos = abs_byte_end.max(pos + 1);
        }
    }

    spans.sort_by_key(|s| s.start);
    spans
}

fn resolve_created_at(stored: i64, file_path: &str) -> i64 {
    if stored > 0 {
        return stored;
    }
    std::fs::metadata(file_path)
        .ok()
        .and_then(|m| m.created().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn build_smart_snippet(
    line: &str,
    kind: SmartPatternKind,
    byte_start: usize,
    _byte_end: usize,
) -> (String, Vec<SelectionSpan>) {
    let char_start = line[..byte_start].chars().count();
    let total_chars = line.chars().count();
    let left_c = char_start.saturating_sub(65);
    let right_c = (char_start + 135).min(total_chars);
    let win_start_b = line.char_indices().nth(left_c).map(|(i, _)| i).unwrap_or(0);
    let win_end_b = line
        .char_indices()
        .nth(right_c)
        .map(|(i, _)| i)
        .unwrap_or(line.len());
    let mut slice = line[win_start_b..win_end_b].to_string();
    let mut prefix_u16 = 0usize;
    if left_c > 0 {
        slice = format!("…{slice}");
        prefix_u16 = 1;
    }
    if right_c < total_chars {
        slice.push('…');
    }
    let slice_body_offset = if left_c > 0 { '…'.len_utf8() } else { 0 };
    let search_slice = &slice[slice_body_offset
        ..slice.len().saturating_sub(if right_c < total_chars {
            '…'.len_utf8()
        } else {
            0
        })];
    let mut spans = Vec::new();
    for (ms, me) in find_smart_matches_in_line(search_slice, kind) {
        let su16 = prefix_u16 + search_slice[..ms].encode_utf16().count();
        let eu16 = prefix_u16 + search_slice[..me].encode_utf16().count();
        spans.push(SelectionSpan {
            start: su16,
            end: eu16,
            term: search_slice[ms..me].to_string(),
        });
    }
    (slice, spans)
}

fn scan_zstd_fragments_smart(
    zstd_blob: &[u8],
    kind: SmartPatternKind,
    max_hits: usize,
) -> (Vec<FragmentHit>, usize) {
    let mut hits = Vec::new();
    let mut total_hits = 0usize;
    let mut line_char_offset_u16 = 0usize;
    let cap = max_hits.max(1);

    decode_zstd_lines_early(zstd_blob, |line_idx, line| {
        let line_len_u16 = line.encode_utf16().count();
        for (ms, me) in find_smart_matches_in_line(line, kind) {
            total_hits += 1;
            if hits.len() < cap {
                let col_u16 = line[..ms].encode_utf16().count();
                let len_u16 = line[ms..me].encode_utf16().count();
                let trimmed = line.trim();
                let lead_u16 = line
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .map(|c| c.len_utf16())
                    .sum::<usize>();
                let sel_start = col_u16.saturating_sub(lead_u16);
                let matched_str = line[ms..me].to_string();
                hits.push(FragmentHit {
                    hit_index: hits.len(),
                    line_number: line_idx + 1,
                    column: col_u16 + 1,
                    char_offset: line_char_offset_u16 + col_u16,
                    length: len_u16,
                    snippet: trimmed.chars().take(240).collect(),
                    selection: vec![SelectionSpan {
                        start: sel_start,
                        end: sel_start + len_u16,
                        term: matched_str.clone(),
                    }],
                    matched_term: matched_str,
                });
            }
        }
        line_char_offset_u16 += line_len_u16 + 1;
        hits.len() < cap
    });

    (hits, total_hits)
}

fn scan_zstd_fragments_regex(
    zstd_blob: &[u8],
    re: &Regex,
    max_hits: usize,
) -> (Vec<FragmentHit>, usize) {
    let mut hits = Vec::new();
    let mut total_hits = 0usize;
    let mut line_char_offset_u16 = 0usize;
    let cap = max_hits.max(1);

    decode_zstd_lines_early(zstd_blob, |line_idx, line| {
        let line_len_u16 = line.encode_utf16().count();
        for m in re.find_iter(line) {
            if m.start() == m.end() {
                continue;
            }
            total_hits += 1;
            if hits.len() < cap {
                let col_u16 = line[..m.start()].encode_utf16().count();
                let len_u16 = line[m.start()..m.end()].encode_utf16().count();
                let trimmed = line.trim();
                let lead_u16 = line
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .map(|c| c.len_utf16())
                    .sum::<usize>();
                let sel_start = col_u16.saturating_sub(lead_u16);
                hits.push(FragmentHit {
                    hit_index: hits.len(),
                    line_number: line_idx + 1,
                    column: col_u16 + 1,
                    char_offset: line_char_offset_u16 + col_u16,
                    length: len_u16,
                    snippet: trimmed.chars().take(240).collect(),
                    selection: vec![SelectionSpan {
                        start: sel_start,
                        end: sel_start + len_u16,
                        term: m.as_str().to_string(),
                    }],
                    matched_term: m.as_str().to_string(),
                });
            }
        }
        line_char_offset_u16 += line_len_u16 + 1;
        hits.len() < cap
    });

    (hits, total_hits)
}

fn scan_zstd_fragments(
    zstd_blob: &[u8],
    terms: &[String],
    max_hits: usize,
) -> (Vec<FragmentHit>, usize) {
    if terms.is_empty() {
        return (Vec::new(), 0);
    }

    let lowered_terms: Vec<String> = terms
        .iter()
        .map(|t| normalize_turkish_fold(t.trim()))
        .filter(|t| !t.is_empty())
        .collect();

    if lowered_terms.is_empty() {
        return (Vec::new(), 0);
    }

    let mut hits = Vec::new();
    let mut total_hits = 0usize;
    let mut line_char_offset_u16 = 0usize;
    let cap = max_hits.max(1);

    decode_zstd_lines_early(zstd_blob, |line_idx, line| {
        let line_len_u16 = line.encode_utf16().count();
        let (folded_line, map) = fold_with_utf16_map(line);

        let mut line_matches: Vec<(usize, usize, String)> = Vec::new();
        for needle in &lowered_terms {
            let needle_chars = needle.chars().count();
            let mut pos = 0usize;
            while let Some(rel) = folded_line[pos..].find(needle.as_str()) {
                let start_b = pos + rel;
                let end_b = start_b + needle.len();
                let c_start = folded_line[..start_b].chars().count();
                let c_end = c_start + needle_chars;
                if let (Some(&(u16_col, _)), Some(&(_, u16_end))) =
                    (map.get(c_start), map.get(c_end.saturating_sub(1)))
                {
                    let len_u16 = u16_end.saturating_sub(u16_col);
                    line_matches.push((u16_col, len_u16, slice_utf16(line, u16_col, u16_end)));
                }
                pos = end_b.max(pos + 1);
            }
        }

        line_matches.sort_by_key(|m| m.0);

        for (col_u16, len_u16, matched) in line_matches {
            total_hits += 1;
            if hits.len() < cap {
                let trimmed = line.trim();
                let lead_u16 = line
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .map(|c| c.len_utf16())
                    .sum::<usize>();

                let trimmed_len_u16 = trimmed.encode_utf16().count();
                let (snippet, sel_start) = if trimmed_len_u16 > 180 {
                    let center = col_u16.saturating_sub(lead_u16);
                    let window_start = center.saturating_sub(60);
                    let window_end = (center + len_u16 + 80).min(trimmed_len_u16);
                    let sliced = slice_utf16(trimmed, window_start, window_end);
                    let prefix = if window_start > 0 { "…" } else { "" };
                    let suffix = if window_end < trimmed_len_u16 {
                        "…"
                    } else {
                        ""
                    };
                    let s_start = prefix.encode_utf16().count() + (center - window_start);
                    (format!("{prefix}{sliced}{suffix}"), s_start)
                } else {
                    (trimmed.to_string(), col_u16.saturating_sub(lead_u16))
                };

                hits.push(FragmentHit {
                    hit_index: hits.len(),
                    line_number: line_idx + 1,
                    column: col_u16 + 1,
                    char_offset: line_char_offset_u16 + col_u16,
                    length: len_u16,
                    snippet,
                    selection: vec![SelectionSpan {
                        start: sel_start,
                        end: sel_start + len_u16,
                        term: matched.clone(),
                    }],
                    matched_term: matched,
                });
            }
        }

        line_char_offset_u16 += line_len_u16 + 1;
        hits.len() < cap
    });

    (hits, total_hits)
}

fn has_adjacent_pair_order_insensitive(text: &str, terms: &[String]) -> bool {
    if terms.len() < 2 {
        return false;
    }
    let folded = normalize_turkish_fold(text);
    for pair in terms.windows(2) {
        let a = normalize_turkish_fold(pair[0].trim());
        let b = normalize_turkish_fold(pair[1].trim());
        if a.is_empty() || b.is_empty() {
            continue;
        }
        if check_adjacent_ordered(&folded, &a, &b) || check_adjacent_ordered(&folded, &b, &a) {
            return true;
        }
    }
    false
}

fn check_adjacent_ordered(haystack: &str, left: &str, right: &str) -> bool {
    let mut pos = 0usize;
    while let Some(rel) = haystack[pos..].find(left) {
        let after_idx = pos + rel + left.len();
        let rest = &haystack[after_idx..];
        let mut sep_bytes = 0usize;
        let mut sep_chars = 0usize;
        for ch in rest.chars() {
            if matches!(ch, ' ' | '\t' | ',' | ';' | ':' | '-' | '\r' | '\n') && sep_chars < 4 {
                sep_bytes += ch.len_utf8();
                sep_chars += 1;
            } else {
                break;
            }
        }
        if sep_chars > 0 && rest[sep_bytes..].starts_with(right) {
            return true;
        }
        pos = after_idx.max(pos + 1);
    }
    false
}

fn slice_utf16(s: &str, start_u16: usize, end_u16: usize) -> String {
    let mut cur = 0usize;
    let mut out = String::new();
    for ch in s.chars() {
        let len = ch.len_utf16();
        if cur >= start_u16 && cur + len <= end_u16 {
            out.push(ch);
        }
        cur += len;
        if cur >= end_u16 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("mimoscan_test_{name}_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn indexes_searches_zstd_turkish_regex_and_saved_searches() {
        let path = temp_db("search_zstd");
        let db = IndexDb::open(path.clone()).unwrap();

        db.upsert_batch(&[
            FileUpsert {
                path: "C:\\demo\\Ö B REHBER.xlsx".into(),
                name: "Ö B REHBER.xlsx".into(),
                dir: "C:\\demo".into(),
                ext: "xlsx".into(),
                category: "office".into(),
                size: 4096,
                last_modify: 1_700_000_000_000,
                created_at: 1_699_000_000_000,
                line_count: 2,
                encoding: "XLSX/XML".into(),
                text: "EMRE BİÇİCİ\t0593 511 66 26\tMESUT DEMİRCİ \t0505 330 14 68\tTC: 10000000146\tTEL: +90 507 908 21 45".into(),
            },
            FileUpsert {
                path: "C:\\demo\\draft.txt".into(),
                name: "draft.txt".into(),
                dir: "C:\\demo".into(),
                ext: "txt".into(),
                category: "text".into(),
                size: 64,
                last_modify: 1_700_000_000_000,
                created_at: 1_699_000_000_000,
                line_count: 1,
                encoding: "UTF-8".into(),
                text: "Rust draft 0505-111-22-33 sahte TC: 12345678901 taslak metni.".into(),
            },
        ])
        .unwrap();

        let res = db
            .search(&SearchRequest {
                query: "demirci".into(),
                limit: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(res.total_hits, 1);
        assert_eq!(res.category_counts.get("office").copied(), Some(1));

        let name_res = db
            .search(&SearchRequest {
                query: "REHBER".into(),
                name_only: true,
                limit: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(name_res.total_hits, 1);

        let comma_res = db
            .search(&SearchRequest {
                query: "demirci,, taslak".into(),
                limit: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(comma_res.total_hits, 2);

        let triple_dash = db
            .search(&SearchRequest {
                query: "mesut---demirci".into(),
                limit: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(triple_dash.total_hits, 1);

        let triple_bang = db
            .search(&SearchRequest {
                query: "mesut!!!demirci".into(),
                limit: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(triple_bang.total_hits, 1);
        assert_eq!(triple_bang.records[0].name, "draft.txt");

        db.upsert_batch(&[FileUpsert {
            path: "C:\\demo\\asil.txt".into(),
            name: "asil.txt".into(),
            dir: "C:\\demo".into(),
            ext: "txt".into(),
            category: "text".into(),
            size: 128,
            last_modify: 1_700_000_000_000,
            created_at: 1_699_000_000_000,
            line_count: 1,
            encoding: "UTF-8".into(),
            text: "321 KADİR DEMİRCİOĞLU MESUT ALT GELİR".into(),
        }])
        .unwrap();

        let exact_only = db
            .search(&SearchRequest {
                query: "mesut demirci".into(),
                search_mode: Some("exact_only".into()),
                limit: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(exact_only.total_hits, 1);
        assert_eq!(exact_only.records[0].name, "Ö B REHBER.xlsx");

        let exact_first = db
            .search(&SearchRequest {
                query: "mesut demirci".into(),
                search_mode: Some("exact_first".into()),
                limit: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(exact_first.total_hits, 2);
        assert_eq!(exact_first.records[0].name, "Ö B REHBER.xlsx");
        assert!(exact_first.records[0].exact_match);
        assert_eq!(exact_first.records[1].name, "asil.txt");
        assert!(!exact_first.records[1].exact_match);

        let re_res = db
            .search(&SearchRequest {
                query: r"0505[\s-]330".into(),
                limit: 20,
                use_regex: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(re_res.total_hits, 1);

        let saved = db
            .save_search(&SavedSearch {
                id: 0,
                name: "Rehber".into(),
                query: "demirci".into(),
                use_regex: false,
                name_only: false,
                file_category: "office_pdf".into(),
                extension: "".into(),
                size_preset: "all".into(),
                date_preset: "all".into(),
                filter_dir: "all".into(),
                sort_by: "score_desc".into(),
                created_at: 0,
            })
            .unwrap();
        assert_eq!(db.list_saved_searches().unwrap().len(), 1);
        db.delete_saved_search(saved.id).unwrap();
        assert!(db.list_saved_searches().unwrap().is_empty());

        let frags = db
            .get_fragments(&res.records[0].fid, "demirci", 50, false)
            .unwrap();
        assert_eq!(frags.total_hits, 1);
        assert_eq!(res.records[0].created_at, 1_699_000_000_000);

        let tc_res = db
            .search(&SearchRequest {
                query: "@tc".into(),
                limit: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(tc_res.total_hits, 1);
        assert_eq!(tc_res.records[0].name, "Ö B REHBER.xlsx");

        let tel_res = db
            .search(&SearchRequest {
                query: "@tel".into(),
                limit: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(tel_res.total_hits, 2);

        let tel_filtered = db
            .search(&SearchRequest {
                query: "@tel mesut".into(),
                limit: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(tel_filtered.total_hits, 1);
        assert_eq!(tel_filtered.records[0].name, "Ö B REHBER.xlsx");

        drop(db);
        let _ = std::fs::remove_file(path);
    }

    fn upsert_file(db: &IndexDb, path: &str, content: &str) {
        let p = std::path::Path::new(path);
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let dir = p.parent().unwrap().to_string_lossy().to_string();
        db.upsert_batch(&[FileUpsert {
            path: path.into(),
            name,
            dir,
            ext: "txt".into(),
            category: "text".into(),
            size: content.len() as u64,
            last_modify: 1_700_000_000_000,
            created_at: 1_699_000_000_000,
            line_count: 1,
            encoding: "UTF-8".into(),
            text: content.into(),
        }])
        .unwrap();
    }

    #[test]
    fn remove_root_preserves_nested_child_root_files() {
        let path = temp_db("nested_roots");
        let db = IndexDb::open(path.clone()).unwrap();
        let parent = db.add_root("C:\\arsiv").unwrap();
        let child = db.add_root("C:\\arsiv\\alt").unwrap();
        upsert_file(&db, "C:\\arsiv\\ust.txt", "parent file uniquealpha");
        upsert_file(&db, "C:\\arsiv\\alt\\alt.txt", "child file uniquebeta");
        upsert_file(&db, "C:\\arsiv\\alt\\alt2.txt", "child file uniquegamma");
        upsert_file(&db, "C:\\arsiv\\sil.txt", "parent file uniquedelta");

        let removed = db.remove_root(parent.id).unwrap();
        assert_eq!(removed, 2);

        let roots = db.list_roots().unwrap();
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].id, child.id);

        for (q, hits) in [
            ("uniquebeta", 1),
            ("uniquegamma", 1),
            ("uniquedelta", 0),
            ("uniquealpha", 0),
        ] {
            let r = db
                .search(&SearchRequest {
                    query: q.into(),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(r.total_hits, hits, "query {q}");
        }

        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rollback_added_roots_removes_only_new_drive_files() {
        let path = temp_db("rollback_roots");
        let db = IndexDb::open(path.clone()).unwrap();
        let pre = db.add_root("C:\\Users\\Mesut\\Belgeler").unwrap();
        upsert_file(
            &db,
            "C:\\Users\\Mesut\\Belgeler\\eski.txt",
            "preserved preexistingtoken",
        );
        let _drive = db.add_root("C:\\").unwrap();
        upsert_file(&db, "C:\\Temp\\yeni.txt", "rollback newlyindexedtoken");
        upsert_file(
            &db,
            "C:\\Users\\Mesut\\Belgeler\\ek.txt",
            "preserved nestednew token",
        );
        upsert_file(&db, "D:\\veri\\harici.txt", "rollback externalnewtoken");

        let (removed_roots, removed_files) = db
            .rollback_added_roots(
                &["C:\\".to_string(), "D:\\".to_string()],
                std::slice::from_ref(&pre.path),
            )
            .unwrap();
        assert_eq!(removed_roots, 1);
        assert_eq!(removed_files, 2);

        let roots = db.list_roots().unwrap();
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].path, "C:\\Users\\Mesut\\Belgeler");

        for (q, hits) in [
            ("preexistingtoken", 1),
            ("nestednew", 1),
            ("newlyindexedtoken", 0),
            ("externalnewtoken", 0),
        ] {
            let r = db
                .search(&SearchRequest {
                    query: q.into(),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(r.total_hits, hits, "query {q}");
        }

        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn cancel_epoch_marks_previous_searches_cancelled() {
        let path = temp_db("cancel_epoch");
        let db = IndexDb::open(path.clone()).unwrap();
        let epoch = db.search_epoch();
        assert!(!db.is_search_cancelled(epoch));
        db.cancel_active_searches();
        assert!(db.is_search_cancelled(epoch));
        assert!(!db.is_search_cancelled(db.search_epoch()));
        drop(db);
        let _ = std::fs::remove_file(&path);
    }
}
