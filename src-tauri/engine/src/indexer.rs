use crate::db::{normalize_root_path, ExistingAuditMeta, ExistingFileMeta, FileUpsert, IndexDb};
use crate::extractor::{
    check_file_support, extract_text_with_reason, is_drive_root, is_excluded_path,
    is_supported_file, is_system_excluded_rel, should_skip_system_dirs, ExtractionOutcome,
    FileSupportCheck,
};
use crate::models::{FileAuditEntry, IndexLogEntry, IndexPhase, IndexProgressEvent, OcrConfig};
use crate::scan_preview::{preview_index_scan, ScanPreviewProgress, ScanPreviewReport};
use chrono::Local;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rayon::prelude::*;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};
use walkdir::WalkDir;

pub type ProgressCallback = Arc<dyn Fn(IndexProgressEvent) + Send + Sync>;
pub type LogCallback = Arc<dyn Fn(IndexLogEntry) + Send + Sync>;
pub type PreviewCallback = Arc<dyn Fn(ScanPreviewProgress) + Send + Sync>;

const MAX_LOG_ENTRIES: usize = 600;
/// Tarama sırasında bellekte biriktirilecek en fazla dosya sayısı.
/// Bu sayıya ulaşınca grup hemen ayrıştırılıp veritabanına yazılır.
const PARSE_BATCH_SIZE: usize = 192;
/// Üretici (Rayon) ile tüketici (DB yazıcı) arasındaki sınırlı kanal kapasitesi.
const PARSE_CHANNEL_CAPACITY: usize = 16;

struct PendingParseItem {
    path: PathBuf,
    ext: String,
    category: String,
    size: u64,
    last_modify: i64,
    created_at: i64,
}

enum ChunkOutcome {
    Upsert(FileUpsert),
    Audit(FileAuditEntry),
}

pub struct IndexerService {
    db: Arc<IndexDb>,
    progress: Arc<Mutex<IndexProgressEvent>>,
    logs: Arc<Mutex<VecDeque<IndexLogEntry>>>,
    syncing: Arc<AtomicBool>,
    cancel_requested: Arc<AtomicBool>,
    last_cancelled: Arc<AtomicBool>,
    last_progress_emit: Arc<Mutex<Option<(Instant, crate::models::IndexPhase)>>>,
    watcher_active: Arc<AtomicBool>,
    watcher_handle: Mutex<Option<WatcherState>>,
    on_progress: Mutex<Option<ProgressCallback>>,
    on_log: Mutex<Option<LogCallback>>,
    preview_cancel: Arc<AtomicBool>,
    preview_running: Arc<AtomicBool>,
    on_preview: Mutex<Option<PreviewCallback>>,
    /// Index değiştirilirken/silinirken bu oturuma ait tüm arka plan işleri durdurmak için.
    shutdown: Arc<AtomicBool>,
    /// Kapanışta hâlâ çalışan arka plan iş parçacığı sayısı (DB tutamaçları bırakılana kadar).
    bg_workers: Arc<AtomicUsize>,
}

struct WatcherState {
    _watcher: RecommendedWatcher,
    stop_tx: mpsc::Sender<()>,
}

/// Bir arka plan iş parçacığı başlarken sayacı artırır, iş parçacığı bitince (Drop) azaltır.
struct WorkerGuard(Arc<AtomicUsize>);

impl WorkerGuard {
    fn new(counter: &Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(counter))
    }
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IndexerService {
    pub fn new(db: Arc<IndexDb>) -> Self {
        Self {
            db,
            progress: Arc::new(Mutex::new(IndexProgressEvent::default())),
            logs: Arc::new(Mutex::new(VecDeque::with_capacity(MAX_LOG_ENTRIES))),
            syncing: Arc::new(AtomicBool::new(false)),
            cancel_requested: Arc::new(AtomicBool::new(false)),
            last_cancelled: Arc::new(AtomicBool::new(false)),
            last_progress_emit: Arc::new(Mutex::new(None)),
            watcher_active: Arc::new(AtomicBool::new(false)),
            watcher_handle: Mutex::new(None),
            on_progress: Mutex::new(None),
            on_log: Mutex::new(None),
            preview_cancel: Arc::new(AtomicBool::new(false)),
            preview_running: Arc::new(AtomicBool::new(false)),
            on_preview: Mutex::new(None),
            shutdown: Arc::new(AtomicBool::new(false)),
            bg_workers: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Bu oturumu kapatmaya başlar: zamanlayıcı/izleyici durdurulur, süren eşitleme ve
    /// tarama önizlemesi iptal edilir. Kısa süre içinde tüm arka plan iş parçacıkları çıkar.
    pub fn begin_shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.cancel_requested.store(true, Ordering::SeqCst);
        self.preview_cancel.store(true, Ordering::SeqCst);
        self.stop_watcher();
    }

    pub fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::SeqCst)
    }

    /// Kapanış tamamlanana kadar bekler: eşitleme, tarama önizlemesi ve tüm arka plan
    /// iş parçacıkları bitmiş olmalıdır. Zaman aşımında false döner.
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let started = Instant::now();
        loop {
            let busy = self.syncing.load(Ordering::SeqCst)
                || self.preview_running.load(Ordering::SeqCst)
                || self.bg_workers.load(Ordering::SeqCst) > 0;
            if !busy {
                return true;
            }
            if started.elapsed() >= timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    pub fn set_scan_preview_callback(&self, cb: PreviewCallback) {
        if let Ok(mut guard) = self.on_preview.lock() {
            *guard = Some(cb);
        }
    }

    pub fn cancel_scan_preview(&self) {
        self.preview_cancel.store(true, Ordering::SeqCst);
    }

    pub fn run_scan_preview(&self, target_root: Option<&str>) -> Result<ScanPreviewReport, String> {
        if self.is_shutdown() {
            return Err("Bu index artık etkin değil.".to_string());
        }
        if self
            .preview_running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("Zaten bir tarama önizlemesi çalışıyor.".to_string());
        }
        self.preview_cancel.store(false, Ordering::SeqCst);
        let cb = |ev: ScanPreviewProgress| {
            if let Ok(guard) = self.on_preview.lock() {
                if let Some(callback) = guard.as_ref() {
                    callback(ev);
                }
            }
        };
        let result = preview_index_scan(&self.db, target_root, &self.preview_cancel, &cb);
        self.preview_running.store(false, Ordering::SeqCst);
        result
    }

    pub fn set_progress_callback(&self, cb: ProgressCallback) {
        if let Ok(mut guard) = self.on_progress.lock() {
            *guard = Some(cb);
        }
    }

    pub fn set_log_callback(&self, cb: LogCallback) {
        if let Ok(mut guard) = self.on_log.lock() {
            *guard = Some(cb);
        }
    }

    pub fn progress_snapshot(&self) -> IndexProgressEvent {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }

    pub fn get_logs(&self) -> Vec<IndexLogEntry> {
        self.logs
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_logs(&self) {
        if let Ok(mut q) = self.logs.lock() {
            q.clear();
        }
    }

    pub fn cancel_sync(&self) {
        self.cancel_requested.store(true, Ordering::SeqCst);
        self.push_log(
            "warn",
            "SyncIndex",
            "",
            "Kullanıcı tarafından durdurma istendi.",
        );
    }

    pub fn is_watcher_active(&self) -> bool {
        self.watcher_active.load(Ordering::Relaxed)
    }

    pub fn is_syncing(&self) -> bool {
        self.syncing.load(Ordering::SeqCst)
    }

    pub fn was_last_sync_cancelled(&self) -> bool {
        self.last_cancelled.load(Ordering::SeqCst)
    }

    pub fn start_scheduler(self: &Arc<Self>) {
        if self.is_shutdown() {
            return;
        }
        let svc = Arc::clone(self);
        let worker_guard = WorkerGuard::new(&self.bg_workers);
        std::thread::spawn(move || {
            let _worker_guard = worker_guard;
            let mut last_interval_run = Instant::now();
            let mut last_daily_date: Option<String> = None;

            loop {
                // 30 saniyelik bekleme; kapanış sinyali gelirse en fazla 1 saniye içinde çık.
                for _ in 0..30 {
                    if svc.shutdown.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
                if svc.shutdown.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(settings) = svc.db.get_settings() else {
                    continue;
                };
                match settings.schedule_mode.as_str() {
                    "interval_hours" => {
                        let hrs = settings.schedule_interval_hours.max(1);
                        if last_interval_run.elapsed() >= Duration::from_secs(hrs * 3600) {
                            last_interval_run = Instant::now();
                            svc.push_log(
                                "info",
                                "Schedule",
                                "",
                                &format!("Zamanlanmış tarama başlatıldı (her {hrs} saatte bir)"),
                            );
                            svc.start_background_sync(None);
                        }
                    }
                    "daily_time" => {
                        let now = Local::now();
                        let hm = now.format("%H:%M").to_string();
                        let today = now.format("%Y-%m-%d").to_string();
                        if hm == settings.schedule_daily_time.trim()
                            && last_daily_date.as_deref() != Some(today.as_str())
                        {
                            last_daily_date = Some(today);
                            svc.push_log(
                                "info",
                                "Schedule",
                                "",
                                &format!("Günlük zamanlanmış tarama başlatıldı ({hm})"),
                            );
                            svc.start_background_sync(None);
                        }
                    }
                    _ => {}
                }
            }
        });
    }

    pub fn reindex_single_file(&self, fid_str: &str) -> Result<bool, String> {
        let path_str = self.db.get_file_path_by_fid(fid_str)?;
        let p = Path::new(&path_str);
        if !p.exists() {
            self.db.delete_by_path(&path_str)?;
            return Ok(false);
        }

        let settings = self.db.get_settings()?;
        let max_bytes = settings.max_file_size_mb.max(1) * 1024 * 1024;
        let Some((ext, category)) = is_supported_file(p, &settings) else {
            return Err("Dosya uzantısı mevcut ayarlarda desteklenmiyor.".to_string());
        };
        let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
        let size = meta.len();
        let last_modify = meta_mtime_ms(&meta);
        let created_at = meta_ctime_ms(&meta);
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let dir = p
            .parent()
            .map(|d| d.to_string_lossy().to_string())
            .unwrap_or_default();

        let ocr = OcrConfig::from_settings(&settings);
        match extract_text_with_reason(p, max_bytes, settings.index_archives, &ocr) {
            ExtractionOutcome::Extracted(doc) => {
                self.db.upsert_batch(&[FileUpsert {
                    path: path_str.clone(),
                    name,
                    dir,
                    ext,
                    category: category.to_string(),
                    size,
                    last_modify,
                    created_at,
                    line_count: doc.line_count,
                    encoding: doc.encoding,
                    text: doc.text,
                }])?;
                self.push_log(
                    "info",
                    "Reindex",
                    &path_str,
                    "Dosya tekil olarak yeniden indekslendi.",
                );
                Ok(true)
            }
            ExtractionOutcome::Skipped(reason) | ExtractionOutcome::Error(reason) => Err(reason),
        }
    }

    pub fn start_background_sync(self: &Arc<Self>, target_root: Option<String>) -> bool {
        if self.is_shutdown() {
            return false;
        }
        if self
            .syncing
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return false;
        }
        self.cancel_requested.store(false, Ordering::SeqCst);

        let svc = Arc::clone(self);
        let worker_guard = WorkerGuard::new(&self.bg_workers);
        std::thread::spawn(move || {
            let _worker_guard = worker_guard;
            if !svc.shutdown.load(Ordering::SeqCst) {
                let _ = svc.run_sync_blocking(target_root.as_deref());
            }
            svc.syncing.store(false, Ordering::SeqCst);
        });
        true
    }

    pub fn run_sync_blocking(&self, target_root: Option<&str>) -> Result<(), String> {
        if self.is_shutdown() {
            return Ok(());
        }
        self.last_cancelled.store(false, Ordering::SeqCst);
        let settings = self.db.get_settings()?;
        let max_bytes = settings.max_file_size_mb.max(1) * 1024 * 1024;
        let ocr_config = OcrConfig::from_settings(&settings);
        let ocr_enabled = ocr_config.enabled;
        let index_archives = settings.index_archives;
        let skip_system_dirs = should_skip_system_dirs(&settings);
        let roots = self.db.list_roots()?;

        let active_roots: Vec<String> = roots
            .into_iter()
            .filter(|r| r.enabled)
            .filter(|r| match target_root {
                Some(t) => r.path.eq_ignore_ascii_case(&normalize_root_path(t)),
                None => true,
            })
            .map(|r| r.path)
            .collect();

        if active_roots.is_empty() {
            self.emit_progress(IndexProgressEvent {
                phase: IndexPhase::Idle,
                running: false,
                message: "İndekslenecek etkin klasör yok".to_string(),
                ..Default::default()
            });
            return Ok(());
        }

        self.push_log(
            "info",
            "SyncIndex",
            "",
            &format!(
                "Senkronizasyon başladı ({} klasör, OCR: {}, Arşiv: {})",
                active_roots.len(),
                if ocr_enabled { "Açık" } else { "Kapalı" },
                if index_archives { "Açık" } else { "Kapalı" }
            ),
        );

        let mut total_scanned = 0usize;
        let mut total_indexed = 0usize;
        let mut total_skipped = 0usize;
        let mut total_removed = 0usize;
        let mut total_processed = 0usize;

        for root_path in &active_roots {
            if self.cancel_requested.load(Ordering::Relaxed) {
                break;
            }
            let root = Path::new(root_path);
            if !root.exists() {
                self.push_log("warn", "ScanFile", root_path, "Klasör diskte bulunamadı.");
                continue;
            }

            self.emit_progress(IndexProgressEvent {
                phase: IndexPhase::ScanFile,
                root_path: root_path.clone(),
                current_file: root_path.clone(),
                scanned_count: total_scanned,
                indexed_count: total_indexed,
                skipped_count: total_skipped,
                removed_count: total_removed,
                processed_count: total_processed,
                total_estimated: 0,
                running: true,
                message: format!("Klasör taranıyor: {root_path}"),
            });

            let existing = self.db.snapshot_root_files(root_path)?;
            let existing_audit = self.db.snapshot_root_audit(root_path)?;
            let mut seen_paths_lower: HashSet<String> = HashSet::new();
            let mut pending_parse: Vec<PendingParseItem> = Vec::with_capacity(64);
            let mut audit_skips: Vec<FileAuditEntry> = Vec::new();
            let now_ms = chrono::Utc::now().timestamp_millis();
            let skip_system_for_root = skip_system_dirs && is_drive_root(root);
            let mut root_parse_total = 0usize;

            let walker = WalkDir::new(root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|entry| {
                    if entry.depth() == 0 {
                        return true;
                    }
                    let rel = entry.path().strip_prefix(root).unwrap_or(entry.path());
                    if skip_system_for_root && is_system_excluded_rel(rel) {
                        return false;
                    }
                    !is_excluded_path(rel, &settings)
                });

            for entry in walker.flatten() {
                if self.cancel_requested.load(Ordering::Relaxed) {
                    break;
                }
                if !entry.file_type().is_file() {
                    continue;
                }
                let p = entry.path();
                let rel = p.strip_prefix(root).unwrap_or(p);
                if skip_system_for_root && is_system_excluded_rel(rel) {
                    continue;
                }
                let full_path = p.to_string_lossy().to_string();
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let key = full_path.to_lowercase();
                seen_paths_lower.insert(key.clone());
                total_scanned += 1;

                let meta = match entry.metadata() {
                    Ok(m) => m,
                    Err(e) => {
                        total_skipped += 1;
                        audit_skips.push(FileAuditEntry {
                            path: full_path,
                            name,
                            ext: p
                                .extension()
                                .map(|x| x.to_string_lossy().to_ascii_lowercase())
                                .unwrap_or_default(),
                            category: "other".to_string(),
                            size: 0,
                            last_modify: 0,
                            ocr_used: false,
                            status: "error".to_string(),
                            reason: format!("Dosya bilgisi okunamadı: {e}"),
                            updated_at: now_ms,
                        });
                        continue;
                    }
                };
                let size = meta.len();
                let last_modify = meta_mtime_ms(&meta);

                if is_excluded_path(rel, &settings) {
                    total_skipped += 1;
                    audit_skips.push(FileAuditEntry {
                        path: full_path,
                        name,
                        ext: p
                            .extension()
                            .map(|x| x.to_string_lossy().to_ascii_lowercase())
                            .unwrap_or_default(),
                        category: "excluded".to_string(),
                        size,
                        last_modify,
                        ocr_used: false,
                        status: "skipped".to_string(),
                        reason: "Hariç tutulan klasör/yol kuralı".to_string(),
                        updated_at: now_ms,
                    });
                    continue;
                }

                let (ext, category) = match check_file_support(p, &settings) {
                    FileSupportCheck::Supported { ext, category } => (ext, category),
                    FileSupportCheck::Unsupported { ext, reason } => {
                        total_skipped += 1;
                        audit_skips.push(FileAuditEntry {
                            path: full_path,
                            name,
                            ext,
                            category: "unsupported".to_string(),
                            size,
                            last_modify,
                            ocr_used: false,
                            status: "skipped".to_string(),
                            reason,
                            updated_at: now_ms,
                        });
                        continue;
                    }
                };

                if size == 0 {
                    total_skipped += 1;
                    audit_skips.push(FileAuditEntry {
                        path: full_path,
                        name,
                        ext,
                        category: category.to_string(),
                        size,
                        last_modify,
                        ocr_used: false,
                        status: "skipped".to_string(),
                        reason: "Boş dosya (0 B)".to_string(),
                        updated_at: now_ms,
                    });
                    continue;
                }

                if size > max_bytes {
                    total_skipped += 1;
                    audit_skips.push(FileAuditEntry {
                        path: full_path,
                        name,
                        ext,
                        category: category.to_string(),
                        size,
                        last_modify,
                        ocr_used: false,
                        status: "skipped".to_string(),
                        reason: format!(
                            "Maksimum boyut sınırını aşıyor (>{} MB)",
                            settings.max_file_size_mb
                        ),
                        updated_at: now_ms,
                    });
                    continue;
                }

                if let Some(prev) = existing.get(&key) {
                    if prev.last_modify == last_modify && prev.size == size {
                        continue;
                    }
                }

                if let Some(ExistingAuditMeta {
                    status,
                    reason,
                    size: prev_size,
                    last_modify: prev_mtime,
                    ocr_used: prev_ocr,
                }) = existing_audit.get(&key)
                {
                    if *prev_mtime == last_modify && *prev_size == size && status != "indexed" {
                        let ocr_just_enabled = ocr_enabled
                            && !*prev_ocr
                            && (category == "image"
                                || reason.contains("OCR")
                                || matches!(ext.as_str(), "pdf" | "docx" | "xlsx" | "pptx"));
                        // Eski sürümde OCR kapalıyken atlanan taranmış PDF'leri yeni OCR akışıyla bir kez yeniden dene
                        let pdf_ocr_retry =
                            ext == "pdf" && reason.contains("PDF metin katmanı yok");
                        let archive_just_enabled =
                            index_archives && category == "archive" && reason.contains("Arşiv");
                        let size_limit_raised =
                            reason.contains("boyut sınırını") && size <= max_bytes;
                        let newly_supported = reason.contains("Desteklenmeyen dosya türü");
                        if !ocr_just_enabled
                            && !pdf_ocr_retry
                            && !archive_just_enabled
                            && !size_limit_raised
                            && !newly_supported
                        {
                            total_skipped += 1;
                            continue;
                        }
                    }
                }

                let created_at = meta_ctime_ms(&meta);
                pending_parse.push(PendingParseItem {
                    path: p.to_path_buf(),
                    ext,
                    category: category.to_string(),
                    size,
                    last_modify,
                    created_at,
                });

                // Bellek kullanımını sınırlı tut: grup dolunca hemen ayrıştır ve yaz.
                if pending_parse.len() >= PARSE_BATCH_SIZE
                    && !self.cancel_requested.load(Ordering::Relaxed)
                {
                    let batch = std::mem::take(&mut pending_parse);
                    root_parse_total += batch.len();
                    self.process_parse_batch(
                        batch,
                        root_path,
                        total_scanned,
                        total_removed,
                        max_bytes,
                        index_archives,
                        &ocr_config,
                        now_ms,
                        &mut total_processed,
                        &mut total_indexed,
                        &mut total_skipped,
                    );
                }

                if total_scanned.is_multiple_of(250) {
                    self.emit_progress(IndexProgressEvent {
                        phase: IndexPhase::ScanFile,
                        root_path: root_path.clone(),
                        current_file: full_path,
                        scanned_count: total_scanned,
                        indexed_count: total_indexed,
                        skipped_count: total_skipped,
                        removed_count: total_removed,
                        processed_count: total_processed,
                        total_estimated: total_processed + pending_parse.len(),
                        running: true,
                        message: format!("Taranıyor: {total_scanned} dosya incelendi"),
                    });
                }
            }

            if !audit_skips.is_empty() {
                for chunk in audit_skips.chunks(300) {
                    let _ = self.db.upsert_audit_batch(chunk);
                }
            }

            let removed_fids: Vec<i64> = existing
                .iter()
                .filter(|(k, _)| !seen_paths_lower.contains(*k))
                .map(|(_, ExistingFileMeta { fid, .. })| *fid)
                .collect();

            if !removed_fids.is_empty() && !self.cancel_requested.load(Ordering::Relaxed) {
                self.emit_progress(IndexProgressEvent {
                    phase: IndexPhase::SyncIndex,
                    root_path: root_path.clone(),
                    current_file: String::new(),
                    scanned_count: total_scanned,
                    indexed_count: total_indexed,
                    skipped_count: total_skipped,
                    removed_count: total_removed,
                    processed_count: 0,
                    total_estimated: pending_parse.len(),
                    running: true,
                    message: format!(
                        "{} silinen dosya indeksten kaldırılıyor...",
                        removed_fids.len()
                    ),
                });
                total_removed += self.db.delete_by_fids(&removed_fids)?;
            }

            if !self.cancel_requested.load(Ordering::Relaxed) {
                let _ = self
                    .db
                    .prune_missing_audit_for_root(root_path, &seen_paths_lower);
            }

            if !pending_parse.is_empty() && !self.cancel_requested.load(Ordering::Relaxed) {
                let batch = std::mem::take(&mut pending_parse);
                root_parse_total += batch.len();
                self.process_parse_batch(
                    batch,
                    root_path,
                    total_scanned,
                    total_removed,
                    max_bytes,
                    index_archives,
                    &ocr_config,
                    now_ms,
                    &mut total_processed,
                    &mut total_indexed,
                    &mut total_skipped,
                );
            }
            pending_parse.clear();

            self.push_log(
                "info",
                "ParseFile",
                root_path,
                &format!(
                    "Tarama tamamlandı: {total_scanned} dosya görüldü, {root_parse_total} yeni/değişmiş dosya işlendi."
                ),
            );

            if !self.cancel_requested.load(Ordering::Relaxed) {
                self.db.mark_root_synced(root_path)?;
            }
            self.db.checkpoint_wal();
        }

        let cancelled = self.cancel_requested.load(Ordering::Relaxed);
        self.last_cancelled.store(cancelled, Ordering::SeqCst);
        let summary = if cancelled {
            format!("Durduruldu: {total_indexed} yeni/güncel kaydedildi, {total_skipped} atlandı")
        } else {
            format!(
                "Senkronizasyon tamamlandı: {total_scanned} tarandı, {total_indexed} indekslendi, {total_skipped} atlandı, {total_removed} silindi"
            )
        };
        self.push_log("info", "Idle", "", &summary);

        self.emit_progress(IndexProgressEvent {
            phase: IndexPhase::Idle,
            root_path: String::new(),
            current_file: String::new(),
            scanned_count: total_scanned,
            indexed_count: total_indexed,
            skipped_count: total_skipped,
            removed_count: total_removed,
            processed_count: total_processed,
            total_estimated: total_processed,
            running: false,
            message: summary,
        });

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn process_parse_batch(
        &self,
        items: Vec<PendingParseItem>,
        root_path: &str,
        total_scanned: usize,
        total_removed: usize,
        max_bytes: u64,
        index_archives: bool,
        ocr: &OcrConfig,
        now_ms: i64,
        total_processed: &mut usize,
        total_indexed: &mut usize,
        total_skipped: &mut usize,
    ) {
        if items.is_empty() || self.cancel_requested.load(Ordering::Relaxed) {
            return;
        }
        let mut items = items;
        if ocr.pdf_priority {
            // Taranmış PDF'leri grup içinde önce işle (öncelikli OCR kuyruğu)
            items.sort_by_key(|it| if it.ext == "pdf" { 0u8 } else { 1u8 });
        }
        let total_to_parse = items.len();
        let done_counter = AtomicUsize::new(0);
        // Sınırlı kanal: üreticiler, yazıcı yetişemediğinde bloke olur (bellek sınırlı kalır).
        let (res_tx, res_rx) = mpsc::sync_channel::<ChunkOutcome>(PARSE_CHANNEL_CAPACITY);
        let cancel_flag = &self.cancel_requested;
        let indexed_live = AtomicUsize::new(*total_indexed);
        let skipped_live = AtomicUsize::new(*total_skipped);
        let base_processed = *total_processed;

        std::thread::scope(|s| {
            s.spawn(|| {
                let res_tx = res_tx;
                items.par_iter().for_each(|item| {
                    if cancel_flag.load(Ordering::Relaxed) {
                        return;
                    }
                    let path = &item.path;
                    let ext = &item.ext;
                    let category = &item.category;
                    let size = item.size;
                    let last_modify = item.last_modify;
                    let created_at = item.created_at;
                    let full = path.to_string_lossy().to_string();
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let dir = path
                        .parent()
                        .map(|d| d.to_string_lossy().to_string())
                        .unwrap_or_default();

                    if size > 16 * 1024 * 1024 {
                        let mb = size / (1024 * 1024);
                        self.emit_progress(IndexProgressEvent {
                            phase: IndexPhase::ParseFile,
                            root_path: root_path.to_string(),
                            current_file: full.clone(),
                            scanned_count: total_scanned,
                            indexed_count: indexed_live.load(Ordering::Relaxed),
                            skipped_count: skipped_live.load(Ordering::Relaxed),
                            removed_count: total_removed,
                            processed_count: base_processed + done_counter.load(Ordering::Relaxed),
                            total_estimated: total_to_parse,
                            running: true,
                            message: format!("Büyük dosya okunuyor ({mb} MB): {name}"),
                        });
                    }

                    let outcome = extract_text_with_reason(path, max_bytes, index_archives, ocr);
                    let done_now = done_counter.fetch_add(1, Ordering::Relaxed) + 1;

                    match outcome {
                        ExtractionOutcome::Extracted(doc) => {
                            if doc.encoding.contains("OCR") {
                                self.push_log(
                                    "info",
                                    "OCR",
                                    &full,
                                    &format!("OCR başarılı ({})", doc.encoding),
                                );
                            }
                            if size > 16 * 1024 * 1024 {
                                self.push_log(
                                    "info",
                                    "LargeFile",
                                    &full,
                                    &format!(
                                        "Büyük dosya çıkarıldı ({} MB, {})",
                                        size / (1024 * 1024),
                                        doc.encoding
                                    ),
                                );
                            }
                            self.emit_progress(IndexProgressEvent {
                                phase: IndexPhase::ParseFile,
                                root_path: root_path.to_string(),
                                current_file: full.clone(),
                                scanned_count: total_scanned,
                                indexed_count: indexed_live.load(Ordering::Relaxed),
                                skipped_count: skipped_live.load(Ordering::Relaxed),
                                removed_count: total_removed,
                                processed_count: base_processed + done_now,
                                total_estimated: total_to_parse,
                                running: true,
                                message: format!(
                                    "Metin çıkarılıyor ({}/{total_to_parse}): {name}",
                                    done_now
                                ),
                            });
                            let _ = res_tx.send(ChunkOutcome::Upsert(FileUpsert {
                                path: full,
                                name,
                                dir,
                                ext: ext.clone(),
                                category: category.clone(),
                                size,
                                last_modify,
                                created_at,
                                line_count: doc.line_count,
                                encoding: doc.encoding,
                                text: doc.text,
                            }));
                        }
                        ExtractionOutcome::Skipped(reason) => {
                            self.push_log("warn", "ParseFile", &full, &reason);
                            self.emit_progress(IndexProgressEvent {
                                phase: IndexPhase::ParseFile,
                                root_path: root_path.to_string(),
                                current_file: full.clone(),
                                scanned_count: total_scanned,
                                indexed_count: indexed_live.load(Ordering::Relaxed),
                                skipped_count: skipped_live.load(Ordering::Relaxed),
                                removed_count: total_removed,
                                processed_count: base_processed + done_now,
                                total_estimated: total_to_parse,
                                running: true,
                                message: format!("Atlandı ({}/{total_to_parse}): {name}", done_now),
                            });
                            let _ = res_tx.send(ChunkOutcome::Audit(FileAuditEntry {
                                path: full,
                                name,
                                ext: ext.clone(),
                                category: category.clone(),
                                size,
                                last_modify,
                                ocr_used: ocr.enabled,
                                status: "skipped".to_string(),
                                reason,
                                updated_at: now_ms,
                            }));
                        }
                        ExtractionOutcome::Error(reason) => {
                            self.push_log("error", "ParseFile", &full, &reason);
                            self.emit_progress(IndexProgressEvent {
                                phase: IndexPhase::ParseFile,
                                root_path: root_path.to_string(),
                                current_file: full.clone(),
                                scanned_count: total_scanned,
                                indexed_count: indexed_live.load(Ordering::Relaxed),
                                skipped_count: skipped_live.load(Ordering::Relaxed),
                                removed_count: total_removed,
                                processed_count: base_processed + done_now,
                                total_estimated: total_to_parse,
                                running: true,
                                message: format!("Hata ({}/{total_to_parse}): {name}", done_now),
                            });
                            let _ = res_tx.send(ChunkOutcome::Audit(FileAuditEntry {
                                path: full,
                                name,
                                ext: ext.clone(),
                                category: category.clone(),
                                size,
                                last_modify,
                                ocr_used: ocr.enabled,
                                status: "error".to_string(),
                                reason,
                                updated_at: now_ms,
                            }));
                        }
                    }
                });
                drop(res_tx);
            });

            let mut batch_upserts: Vec<FileUpsert> = Vec::new();
            let mut batch_audits: Vec<FileAuditEntry> = Vec::new();
            let mut batch_bytes = 0usize;
            let mut last_flush = Instant::now();

            loop {
                let item_opt = match res_rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(it) => Some(it),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };

                if let Some(item) = item_opt {
                    match item {
                        ChunkOutcome::Upsert(u) => {
                            batch_bytes += u.text.len();
                            batch_upserts.push(u);
                        }
                        ChunkOutcome::Audit(a) => {
                            skipped_live.fetch_add(1, Ordering::Relaxed);
                            batch_audits.push(a);
                        }
                    }
                }

                let flush_audits = batch_audits.len() >= 25
                    || (!batch_audits.is_empty()
                        && last_flush.elapsed() >= Duration::from_millis(400));
                if flush_audits {
                    let _ = self.db.upsert_audit_batch(&batch_audits);
                    batch_audits.clear();
                }

                let flush_upserts = batch_upserts.len() >= 4
                    || batch_bytes >= 2 * 1024 * 1024
                    || (!batch_upserts.is_empty()
                        && last_flush.elapsed() >= Duration::from_millis(400));
                if flush_upserts {
                    self.emit_progress(IndexProgressEvent {
                        phase: IndexPhase::TextIndex,
                        root_path: root_path.to_string(),
                        current_file: batch_upserts
                            .last()
                            .map(|b| b.path.clone())
                            .unwrap_or_default(),
                        scanned_count: total_scanned,
                        indexed_count: indexed_live.load(Ordering::Relaxed),
                        skipped_count: skipped_live.load(Ordering::Relaxed),
                        removed_count: total_removed,
                        processed_count: base_processed + done_counter.load(Ordering::Relaxed),
                        total_estimated: total_to_parse,
                        running: true,
                        message: format!(
                            "FTS5 indeksine kaydediliyor ({} dosya)...",
                            batch_upserts.len()
                        ),
                    });
                    if let Ok(n) = self.db.upsert_batch(&batch_upserts) {
                        indexed_live.fetch_add(n, Ordering::Relaxed);
                    }
                    batch_upserts.clear();
                    batch_bytes = 0;
                    last_flush = Instant::now();
                }
            }

            if !batch_audits.is_empty() {
                let _ = self.db.upsert_audit_batch(&batch_audits);
            }
            if !batch_upserts.is_empty() {
                if let Ok(n) = self.db.upsert_batch(&batch_upserts) {
                    indexed_live.fetch_add(n, Ordering::Relaxed);
                }
            }
        });

        *total_indexed = indexed_live.into_inner();
        *total_skipped = skipped_live.into_inner();
        *total_processed += total_to_parse;
    }

    pub fn stop_watcher(&self) {
        if let Ok(mut guard) = self.watcher_handle.lock() {
            if let Some(old) = guard.take() {
                let _ = old.stop_tx.send(());
            }
        }
        self.watcher_active.store(false, Ordering::Relaxed);
    }

    pub fn restart_watcher(self: &Arc<Self>) -> Result<(), String> {
        self.stop_watcher();
        if self.is_shutdown() {
            return Ok(());
        }

        let settings = self.db.get_settings()?;
        if !settings.watch_enabled {
            return Ok(());
        }

        let all_roots: Vec<PathBuf> = self
            .db
            .list_roots()?
            .into_iter()
            .filter(|r| r.enabled)
            .map(|r| PathBuf::from(r.path))
            .filter(|p| p.exists())
            .collect();
        // Sürücü köklerinde (C:\, D:\ ...) özyinelemeli izleyici çok maliyetlidir;
        // bu kökler için manuel Eşitle (F5) veya zamanlanmış eşitleme kullanılır.
        let skipped_drive_roots = all_roots.iter().filter(|p| is_drive_root(p)).count();
        let roots: Vec<PathBuf> = all_roots
            .into_iter()
            .filter(|p| !is_drive_root(p))
            .collect();

        if skipped_drive_roots > 0 {
            self.push_log(
                "info",
                "Watcher",
                "",
                &format!(
                    "{skipped_drive_roots} sürücü kökü canlı izlemeye dahil edilmedi; bu kökler için Eşitle (F5) veya zamanlanmış tarama kullanılır."
                ),
            );
        }

        if roots.is_empty() {
            return Ok(());
        }

        let (ev_tx, ev_rx) = mpsc::channel::<notify::Result<Event>>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        let mut watcher = notify::recommended_watcher(move |res| {
            let _ = ev_tx.send(res);
        })
        .map_err(|e| format!("Dosya izleyici başlatılamadı: {e}"))?;

        for root in &roots {
            let _ = watcher.watch(root, RecursiveMode::Recursive);
        }

        let db = Arc::clone(&self.db);
        let svc = Arc::clone(self);
        let worker_guard = WorkerGuard::new(&self.bg_workers);
        self.watcher_active.store(true, Ordering::Relaxed);

        std::thread::spawn(move || {
            let _worker_guard = worker_guard;
            let mut dirty_paths: HashSet<PathBuf> = HashSet::new();
            let mut last_event_at: Option<Instant> = None;

            loop {
                if stop_rx.try_recv().is_ok() || svc.shutdown.load(Ordering::Relaxed) {
                    break;
                }

                match ev_rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(Ok(event)) => {
                        if matches!(
                            event.kind,
                            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
                        ) {
                            for p in event.paths {
                                dirty_paths.insert(p);
                            }
                            last_event_at = Some(Instant::now());
                        }
                    }
                    Ok(Err(_)) => {}
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Some(t) = last_event_at {
                            if t.elapsed() >= Duration::from_millis(600) && !dirty_paths.is_empty()
                            {
                                let batch_paths: Vec<PathBuf> = dirty_paths.drain().collect();
                                last_event_at = None;
                                process_watcher_batch(&db, &svc, &batch_paths);
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        if let Ok(mut guard) = self.watcher_handle.lock() {
            *guard = Some(WatcherState {
                _watcher: watcher,
                stop_tx,
            });
        }

        Ok(())
    }

    fn emit_progress(&self, ev: IndexProgressEvent) {
        if let Ok(mut guard) = self.progress.lock() {
            *guard = ev.clone();
        }
        // Arayüzün donmaması için ilerleme olaylarını saniyede ~8 kez ile sınırla.
        // Aşama değişimleri ve işlem sonu (running=false) her zaman anında iletilir.
        let should_emit = if !ev.running {
            true
        } else if let Ok(mut last) = self.last_progress_emit.lock() {
            let send = match last.as_ref() {
                Some((t, phase)) => *phase != ev.phase || t.elapsed() >= Duration::from_millis(120),
                None => true,
            };
            if send {
                *last = Some((Instant::now(), ev.phase.clone()));
            }
            send
        } else {
            true
        };
        if !should_emit {
            return;
        }
        if let Ok(guard) = self.on_progress.lock() {
            if let Some(cb) = guard.as_ref() {
                cb(ev);
            }
        }
    }

    fn push_log(&self, level: &str, phase: &str, file: &str, message: &str) {
        let entry = IndexLogEntry {
            timestamp: chrono::Utc::now().timestamp_millis(),
            level: level.to_string(),
            phase: phase.to_string(),
            file: file.to_string(),
            message: message.to_string(),
        };
        if let Ok(mut q) = self.logs.lock() {
            if q.len() >= MAX_LOG_ENTRIES {
                q.pop_front();
            }
            q.push_back(entry.clone());
        }
        if let Ok(guard) = self.on_log.lock() {
            if let Some(cb) = guard.as_ref() {
                cb(entry);
            }
        }
    }
}

fn process_watcher_batch(db: &Arc<IndexDb>, svc: &Arc<IndexerService>, paths: &[PathBuf]) {
    let Ok(settings) = db.get_settings() else {
        return;
    };
    let root_paths: Vec<PathBuf> = db
        .list_roots()
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.enabled)
        .map(|r| PathBuf::from(r.path))
        .collect();
    let max_bytes = settings.max_file_size_mb.max(1) * 1024 * 1024;
    let ocr = OcrConfig::from_settings(&settings);
    let index_archives = settings.index_archives;
    let now_ms = chrono::Utc::now().timestamp_millis();
    let mut upserts = Vec::new();
    let mut audits = Vec::new();
    let mut removed = 0usize;

    for p in paths {
        let matched = root_paths
            .iter()
            .find_map(|r| p.strip_prefix(r).ok().map(|rel| (r.as_path(), rel)));
        let rel = match matched {
            Some((root, rel)) => {
                if should_skip_system_dirs(&settings)
                    && is_drive_root(root)
                    && is_system_excluded_rel(rel)
                {
                    continue;
                }
                rel
            }
            None => p.as_path(),
        };
        if is_excluded_path(rel, &settings) {
            continue;
        }
        let full = p.to_string_lossy().to_string();
        if !p.exists() {
            if db.delete_by_path(&full).unwrap_or(false) {
                removed += 1;
            }
            continue;
        }
        if !p.is_file() {
            continue;
        }
        let Some((ext, category)) = is_supported_file(p, &settings) else {
            continue;
        };
        let Ok(meta) = std::fs::metadata(p) else {
            continue;
        };
        let size = meta.len();
        let last_modify = meta_mtime_ms(&meta);
        let created_at = meta_ctime_ms(&meta);
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let dir = p
            .parent()
            .map(|d| d.to_string_lossy().to_string())
            .unwrap_or_default();

        match extract_text_with_reason(p, max_bytes, index_archives, &ocr) {
            ExtractionOutcome::Extracted(doc) => {
                svc.push_log("info", "Watcher", &full, "Canlı izleme ile güncellendi");
                upserts.push(FileUpsert {
                    path: full,
                    name,
                    dir,
                    ext,
                    category: category.to_string(),
                    size,
                    last_modify,
                    created_at,
                    line_count: doc.line_count,
                    encoding: doc.encoding,
                    text: doc.text,
                });
            }
            ExtractionOutcome::Skipped(reason) => {
                audits.push(FileAuditEntry {
                    path: full,
                    name,
                    ext,
                    category: category.to_string(),
                    size,
                    last_modify,
                    ocr_used: ocr.enabled,
                    status: "skipped".to_string(),
                    reason,
                    updated_at: now_ms,
                });
            }
            ExtractionOutcome::Error(reason) => {
                audits.push(FileAuditEntry {
                    path: full,
                    name,
                    ext,
                    category: category.to_string(),
                    size,
                    last_modify,
                    ocr_used: ocr.enabled,
                    status: "error".to_string(),
                    reason,
                    updated_at: now_ms,
                });
            }
        }
    }

    if !audits.is_empty() {
        let _ = db.upsert_audit_batch(&audits);
    }

    let upserted = if !upserts.is_empty() {
        db.upsert_batch(&upserts).unwrap_or(0)
    } else {
        0
    };

    if upserted > 0 || removed > 0 {
        svc.emit_progress(IndexProgressEvent {
            phase: IndexPhase::Idle,
            root_path: String::new(),
            current_file: String::new(),
            scanned_count: paths.len(),
            indexed_count: upserted,
            skipped_count: 0,
            removed_count: removed,
            processed_count: upserted,
            total_estimated: upserted,
            running: false,
            message: format!(
                "Canlı izleme güncellendi: +{upserted} güncellendi, -{removed} silindi"
            ),
        });
    }
}

pub fn meta_mtime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn meta_ctime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or_else(|| meta_mtime_ms(meta))
}

pub fn format_export_report(
    query: &str,
    records: &[crate::models::SearchResultRecord],
    format: &str,
) -> String {
    match format {
        "json" => serde_json::to_string_pretty(records).unwrap_or_else(|_| "[]".to_string()),
        "csv" => {
            let mut out = String::from("fid,name,path,ext,size,lastModify,score,snipset\n");
            for r in records {
                let csv_escape = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
                out.push_str(&format!(
                    "{},{},{},{},{},{},{:.2},{}\n",
                    csv_escape(&r.fid),
                    csv_escape(&r.name),
                    csv_escape(&r.file),
                    csv_escape(&r.ext),
                    r.size,
                    r.last_modify,
                    r.score,
                    csv_escape(&r.snipset.replace('\n', " "))
                ));
            }
            out
        }
        _ => {
            let mut out = format!(
                "MimoScan Report for '{}'\nMatched Files({})\n========================================\n\n",
                query,
                records.len()
            );
            for (i, r) in records.iter().enumerate() {
                out.push_str(&format!(
                    "{}. [fid:{}] {}\n   Boyut: {} B | Skor: {:.2}\n   Özet: {}\n\n",
                    i + 1,
                    r.fid,
                    r.file,
                    r.size,
                    r.score,
                    r.snipset
                ));
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::SearchRequest;

    #[test]
    fn syncs_folder_and_detects_updates_deletions_and_audit_reasons() {
        let mut dir = std::env::temp_dir();
        dir.push(format!("mimoscan_sync_dir_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules")).unwrap();

        std::fs::write(
            dir.join("notes.txt"),
            "Tauri masaüstü tam metin arama testi",
        )
        .unwrap();
        std::fs::write(
            dir.join("src\\engine.rs"),
            "pub fn search_fts5() { println!(\"hızlı\"); }",
        )
        .unwrap();
        std::fs::write(dir.join("empty.txt"), "").unwrap();
        std::fs::write(dir.join("photo.png"), [0x89, b'P', b'N', b'G']).unwrap();
        std::fs::write(dir.join("node_modules\\ignored.js"), "should be excluded").unwrap();

        let mut db_path = std::env::temp_dir();
        db_path.push(format!("mimoscan_sync_db_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&db_path);

        let db = Arc::new(IndexDb::open(db_path.clone()).unwrap());
        db.add_root(&dir.to_string_lossy()).unwrap();

        let indexer = IndexerService::new(Arc::clone(&db));
        indexer.run_sync_blocking(None).unwrap();

        let (count, _, _) = db.get_stats().unwrap();
        assert_eq!(count, 2);

        let report = db.get_index_stats_report(None, None, 100).unwrap();
        assert_eq!(report.indexed_count, 2);
        assert_eq!(report.skipped_count, 2);

        let res = db
            .search(&SearchRequest {
                query: "search_fts5".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(res.total_hits, 1);

        std::fs::remove_file(dir.join("notes.txt")).unwrap();
        indexer.run_sync_blocking(None).unwrap();
        let (count2, _, _) = db.get_stats().unwrap();
        assert_eq!(count2, 1);

        drop(indexer);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&db_path);
    }
}
