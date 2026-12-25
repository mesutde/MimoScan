//! Bir index'e ait çalışma oturumu: veritabanı, indeksleyici ve HTTP/MCP sunucusu.
//! Index değiştirme/silme sırasında eski oturum düzgünce kapatılır, yenisi açılır.

use crate::append_log;
use mimoscan_engine::db::IndexDb;
use mimoscan_engine::http_api::HttpApiService;
use mimoscan_engine::indexer::IndexerService;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::Emitter;

pub struct Session {
    pub index_id: String,
    pub db: Arc<IndexDb>,
    pub indexer: Arc<IndexerService>,
    pub http_api: Arc<HttpApiService>,
}

impl Session {
    /// Ayarlara göre canlı izleme, zamanlayıcı ve web/HTTP sunucusunu başlatır.
    fn start_services(&self) {
        let settings = self.db.get_settings().unwrap_or_default();

        if settings.watch_enabled {
            if let Err(e) = self.indexer.restart_watcher() {
                append_log(&format!("Watcher başlatılamadı: {e}"));
            }
        }

        if settings.http_api_enabled {
            if let Err(e) = self.http_api.restart(
                true,
                settings.http_api_port,
                settings.http_bind_all,
                settings.http_access_token.clone(),
            ) {
                append_log(&format!("Web/HTTP sunucusu başlatılamadı: {e}"));
            } else {
                let (_, local_url, lan_url) = self.http_api.is_running();
                append_log(&format!(
                    "Web/HTTP sunucusu dinliyor: {local_url} {lan_url}"
                ));
            }
        }

        self.indexer.start_scheduler();
    }

    /// Kapanmayı başlatır: aramalar iptal, eşitleme/izleme/zamanlayıcı durdurulur,
    /// HTTP sunucusu kapatılır.
    pub fn begin_shutdown(&self) {
        self.db.cancel_active_searches();
        self.indexer.begin_shutdown();
        self.http_api.shutdown();
    }

    /// Tüm arka plan işleri ve DB tutamaçları serbest kalana kadar bekler; sonra WAL'i
    /// veritabanı dosyasına birleştirir. Zaman aşımında false döner.
    pub fn finish_shutdown(&self, timeout: Duration) -> bool {
        let idle = self.indexer.wait_idle(timeout);
        if idle {
            self.db.checkpoint_wal();
        }
        idle
    }

    pub fn shutdown(&self, timeout: Duration) -> bool {
        self.begin_shutdown();
        self.finish_shutdown(timeout)
    }
}

pub fn open_session(
    app: &tauri::AppHandle,
    index_id: &str,
    db_path: PathBuf,
) -> Result<Arc<Session>, String> {
    append_log(&format!(
        "Index açılıyor: {index_id} -> {}",
        db_path.display()
    ));
    let db = Arc::new(IndexDb::open(db_path)?);

    let handle_search = app.clone();
    db.set_search_progress_callback(Arc::new(move |ev| {
        let _ = handle_search.emit("search-progress", ev);
    }));

    let indexer = Arc::new(IndexerService::new(Arc::clone(&db)));

    let handle_preview = app.clone();
    indexer.set_scan_preview_callback(Arc::new(move |ev| {
        let _ = handle_preview.emit("scan-preview-progress", ev);
    }));

    let handle_prog = app.clone();
    indexer.set_progress_callback(Arc::new(move |ev| {
        let _ = handle_prog.emit("index-progress", ev);
    }));

    let handle_log = app.clone();
    indexer.set_log_callback(Arc::new(move |entry| {
        let _ = handle_log.emit("index-log", entry);
    }));

    let http_api = Arc::new(HttpApiService::new(Arc::clone(&db), Arc::clone(&indexer)));

    let session = Arc::new(Session {
        index_id: index_id.to_string(),
        db,
        indexer,
        http_api,
    });
    session.start_services();
    Ok(session)
}

/// Kapanmanın tamamlanması için kullanılan varsayılan üst sınır.
pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(120);

/// Kısa bir bekleme döngüsü (testlerde/çağrı yerlerinde okunabilirlik için).
#[allow(dead_code)]
pub fn wait_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
    let started = Instant::now();
    loop {
        if cond() {
            return true;
        }
        if started.elapsed() >= timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
