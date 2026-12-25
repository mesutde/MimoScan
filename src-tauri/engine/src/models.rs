use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionSpan {
    pub start: usize,
    pub end: usize,
    pub term: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResultRecord {
    pub fid: String,
    pub last_modify: i64,
    #[serde(default)]
    pub created_at: i64,
    pub size: u64,
    pub file: String,
    pub score: f64,
    pub snipset: String,
    pub selection: Vec<SelectionSpan>,
    pub name: String,
    pub dir: String,
    pub ext: String,
    pub category: String,
    pub line_count: usize,
    #[serde(default = "default_true_rec")]
    pub exact_match: bool,
    /// "Tüm indexlerde ara" kapsamında kaydın geldiği index (aktif index aramalarında None).
    #[serde(default)]
    pub index_id: Option<String>,
    #[serde(default)]
    pub index_name: Option<String>,
}

fn default_true_rec() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub query: String,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
    pub file_category: Option<String>,
    pub extension: Option<String>,
    pub size_preset: Option<String>,
    pub date_preset: Option<String>,
    pub filter_dir: Option<String>,
    pub sort_by: Option<String>,
    pub session_id: Option<String>,
    pub request_id: Option<u64>,
    #[serde(default)]
    pub record_history: bool,
    #[serde(default)]
    pub use_regex: bool,
    #[serde(default)]
    pub name_only: bool,
    pub search_mode: Option<String>,
    /// "all" ise arama tüm indexlerde birleştirilerek yapılır (uygulama katmanı işler).
    #[serde(default)]
    pub index_scope: Option<String>,
}

fn default_limit() -> usize {
    100
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub session_id: String,
    pub request_id: u64,
    pub total_hits: usize,
    pub elapsed_ms: u64,
    pub records: Vec<SearchResultRecord>,
    pub fts_query: String,
    pub parsed_terms: Vec<String>,
    pub query_error: Option<String>,
    #[serde(default)]
    pub cancelled: bool,
    pub category_counts: HashMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchProgressEvent {
    pub session_id: String,
    pub request_id: u64,
    pub scanned: usize,
    pub total: usize,
    pub matched: usize,
    pub cancelled: bool,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchSuggestion {
    pub text: String,
    pub kind: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FragmentHit {
    pub hit_index: usize,
    pub line_number: usize,
    pub column: usize,
    pub char_offset: usize,
    pub length: usize,
    pub snippet: String,
    pub selection: Vec<SelectionSpan>,
    pub matched_term: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetFragmentResponse {
    pub fid: String,
    pub file: String,
    pub hits: Vec<FragmentHit>,
    pub total_hits: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawTextResponse {
    pub fid: String,
    pub file: String,
    pub last_modify: i64,
    pub size: u64,
    pub ext: String,
    pub encoding: String,
    pub line_count: usize,
    pub text: String,
    pub truncated: bool,
    pub from_index: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextWindowResponse {
    pub fid: String,
    pub start_line: usize,
    pub end_line: usize,
    pub total_lines: usize,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexRoot {
    pub id: i64,
    pub path: String,
    pub enabled: bool,
    pub last_sync: Option<i64>,
    pub file_count: i64,
    pub total_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum IndexPhase {
    Idle,
    ScanFile,
    ParseFile,
    TextIndex,
    SyncIndex,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexProgressEvent {
    pub phase: IndexPhase,
    pub root_path: String,
    pub current_file: String,
    pub scanned_count: usize,
    pub indexed_count: usize,
    pub skipped_count: usize,
    pub removed_count: usize,
    pub processed_count: usize,
    pub total_estimated: usize,
    pub running: bool,
    pub message: String,
}

impl Default for IndexProgressEvent {
    fn default() -> Self {
        Self {
            phase: IndexPhase::Idle,
            root_path: String::new(),
            current_file: String::new(),
            scanned_count: 0,
            indexed_count: 0,
            skipped_count: 0,
            removed_count: 0,
            processed_count: 0,
            total_estimated: 0,
            running: false,
            message: "Hazır".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexLogEntry {
    pub timestamp: i64,
    pub level: String,
    pub phase: String,
    pub file: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrEngineInfo {
    pub id: String,
    pub name: String,
    pub available: bool,
    pub offline: bool,
    pub languages: Vec<String>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub started: bool,
    pub version: String,
    pub db_path: String,
    pub db_dir: String,
    pub indexed_files: i64,
    pub total_bytes: i64,
    pub db_file_bytes: i64,
    pub root_count: i64,
    pub watcher_active: bool,
    pub ocr_enabled: bool,
    pub ocr_engine: String,
    pub http_api_running: bool,
    pub http_api_url: String,
    pub http_lan_url: String,
    #[serde(default)]
    pub detected_lan_ip: String,
    #[serde(default)]
    pub detected_lan_ips: Vec<String>,
    pub available_ocr_engines: Vec<OcrEngineInfo>,
    pub progress: IndexProgressEvent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub max_file_size_mb: u64,
    pub watch_enabled: bool,
    #[serde(default = "default_true")]
    pub skip_system_dirs: bool,
    #[serde(default = "default_exclusion_profile")]
    pub exclusion_profile: String,
    #[serde(default)]
    pub auto_sync_on_startup: bool,
    #[serde(default)]
    pub ocr_enabled: bool,
    #[serde(default = "default_ocr_engine")]
    pub ocr_engine: String,
    #[serde(default = "default_ocr_language")]
    pub ocr_language: String,
    #[serde(default = "default_ocr_pdf_max_pages")]
    pub ocr_pdf_max_pages: u32,
    #[serde(default)]
    pub ocr_pdf_priority: bool,
    #[serde(default)]
    pub skip_scanned_pdf_ocr: bool,
    #[serde(default = "default_ui_language")]
    pub ui_language: String,
    #[serde(default = "default_true")]
    pub index_archives: bool,
    #[serde(default = "default_schedule_mode")]
    pub schedule_mode: String,
    #[serde(default = "default_schedule_hours")]
    pub schedule_interval_hours: u64,
    #[serde(default = "default_schedule_time")]
    pub schedule_daily_time: String,
    #[serde(default)]
    pub http_api_enabled: bool,
    #[serde(default = "default_http_port")]
    pub http_api_port: u16,
    #[serde(default)]
    pub http_bind_all: bool,
    #[serde(default)]
    pub http_access_token: String,
    #[serde(default = "default_true")]
    pub comprehensive_search: bool,
    #[serde(default)]
    pub launch_on_windows_startup: bool,
    #[serde(default = "default_true")]
    pub global_hotkey_enabled: bool,
    pub excluded_dirs: Vec<String>,
    pub excluded_exts: Vec<String>,
}

fn default_ocr_engine() -> String {
    "auto".to_string()
}

fn default_ocr_language() -> String {
    "auto".to_string()
}

fn default_ocr_pdf_max_pages() -> u32 {
    50
}

fn default_exclusion_profile() -> String {
    "custom".to_string()
}

fn default_ui_language() -> String {
    "tr".to_string()
}

#[derive(Debug, Clone)]
pub struct OcrConfig {
    pub enabled: bool,
    pub engine: String,
    pub language: String,
    pub pdf_max_pages: u32,
    pub pdf_priority: bool,
    pub skip_scanned_pdf: bool,
}

impl OcrConfig {
    pub fn from_settings(settings: &AppSettings) -> Self {
        Self {
            enabled: settings.ocr_enabled,
            engine: settings.ocr_engine.clone(),
            language: settings.ocr_language.clone(),
            pdf_max_pages: settings.ocr_pdf_max_pages.clamp(1, 500),
            pdf_priority: settings.ocr_pdf_priority,
            skip_scanned_pdf: settings.skip_scanned_pdf_ocr,
        }
    }

    pub fn off() -> Self {
        Self {
            enabled: false,
            engine: "auto".to_string(),
            language: "auto".to_string(),
            pdf_max_pages: 50,
            pdf_priority: false,
            skip_scanned_pdf: false,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_schedule_mode() -> String {
    "off".to_string()
}

fn default_schedule_hours() -> u64 {
    6
}

fn default_schedule_time() -> String {
    "12:20".to_string()
}

fn default_http_port() -> u16 {
    19780
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            max_file_size_mb: 500,
            watch_enabled: true,
            skip_system_dirs: true,
            exclusion_profile: default_exclusion_profile(),
            auto_sync_on_startup: false,
            ocr_enabled: false,
            ocr_engine: default_ocr_engine(),
            ocr_language: default_ocr_language(),
            ocr_pdf_max_pages: default_ocr_pdf_max_pages(),
            ocr_pdf_priority: false,
            skip_scanned_pdf_ocr: false,
            ui_language: default_ui_language(),
            index_archives: true,
            schedule_mode: default_schedule_mode(),
            schedule_interval_hours: default_schedule_hours(),
            schedule_daily_time: default_schedule_time(),
            http_api_enabled: false,
            http_api_port: default_http_port(),
            http_bind_all: false,
            http_access_token: String::new(),
            comprehensive_search: true,
            launch_on_windows_startup: false,
            global_hotkey_enabled: true,
            excluded_dirs: vec![
                ".git".into(),
                "node_modules".into(),
                "target".into(),
                "dist".into(),
                "build".into(),
                "__pycache__".into(),
                ".venv".into(),
                "$Recycle.Bin".into(),
                "System Volume Information".into(),
            ],
            excluded_exts: vec![
                "tmp".into(),
                "temp".into(),
                "lock".into(),
                "wal".into(),
                "shm".into(),
                "journal".into(),
                "exe".into(),
                "dll".into(),
                "pdb".into(),
                "obj".into(),
                "lib".into(),
                "bin".into(),
                "mp4".into(),
                "mp3".into(),
            ],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHistoryItem {
    pub query: String,
    pub used_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSearch {
    pub id: i64,
    pub name: String,
    pub query: String,
    pub use_regex: bool,
    pub name_only: bool,
    pub file_category: String,
    pub extension: String,
    pub size_preset: String,
    pub date_preset: String,
    pub filter_dir: String,
    pub sort_by: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileAuditEntry {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub category: String,
    pub size: u64,
    pub last_modify: i64,
    pub ocr_used: bool,
    pub status: String,
    pub reason: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasonCount {
    pub reason: String,
    pub status: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryCount {
    pub category: String,
    pub count: i64,
    pub total_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatsReport {
    pub total_audited: i64,
    pub indexed_count: i64,
    pub skipped_count: i64,
    pub error_count: i64,
    pub total_indexed_bytes: i64,
    pub reason_counts: Vec<ReasonCount>,
    pub category_counts: Vec<CategoryCount>,
    pub entries: Vec<FileAuditEntry>,
}
