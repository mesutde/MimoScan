use crate::index_registry::{IndexInfo, IndexRegistry, DEFAULT_INDEX_NAME};
use crate::session::{open_session, Session, SHUTDOWN_TIMEOUT};
use md5::Md5;
use mimoscan_engine::db::IndexDb;
use mimoscan_engine::extractor::{
    extract_text_with_reason, test_path_against_settings, ExtractionOutcome,
};
use mimoscan_engine::http_api::HttpApiService;
use mimoscan_engine::indexer::{format_export_report, IndexerService};
use mimoscan_engine::models::{
    AppSettings, EngineStatus, GetFragmentResponse, IndexLogEntry, IndexRoot, IndexStatsReport,
    OcrConfig, RawTextResponse, SavedSearch, SearchHistoryItem, SearchRequest, SearchResponse,
    SearchResultRecord, TextWindowResponse,
};
use mimoscan_engine::ocr::{detect_ocr_engines, render_pdf_page_preview_base64};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tauri::{Manager, State};

pub static GLOBAL_HOTKEY_ENABLED: AtomicBool = AtomicBool::new(true);

pub struct AppState {
    pub data_dir: PathBuf,
    pub registry: Mutex<IndexRegistry>,
    pub session: RwLock<Arc<Session>>,
    pub switch_lock: Mutex<()>,
    /// "Tüm indexlerde ara" sırasında geçici olarak açılan pasif index veritabanları
    /// (iptal isteği bu DB'lere de ulaşsın diye burada tutulur).
    pub extra_search_dbs: Mutex<Vec<(String, Arc<IndexDb>)>>,
    pub all_search_epoch: AtomicU64,
}

impl AppState {
    pub fn current(&self) -> Arc<Session> {
        self.session
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn db(&self) -> Arc<IndexDb> {
        self.current().db.clone()
    }

    pub fn indexer(&self) -> Arc<IndexerService> {
        self.current().indexer.clone()
    }

    pub fn http_api(&self) -> Arc<HttpApiService> {
        self.current().http_api.clone()
    }

    pub fn registry_lock(&self) -> std::sync::MutexGuard<'_, IndexRegistry> {
        self.registry.lock().unwrap_or_else(|e| e.into_inner())
    }
}

// ---------------------------------------------------------------------------
// Çoklu index yardımcıları
// ---------------------------------------------------------------------------

/// "Tüm indexlerde ara" kapsamındaki (aktif + geçici açılmış pasif DB'ler) süren
/// tüm aramaları iptal eder. Index değiştirme/silme öncesinde de çağrılır.
fn cancel_all_inflight_searches(state: &AppState) {
    state.all_search_epoch.fetch_add(1, Ordering::SeqCst);
    let extras = state
        .extra_search_dbs
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    for (_, db) in extras.iter() {
        db.cancel_active_searches();
    }
}

/// "Tüm indexlerde ara" kayıtlarında fid biçimi: "<index_id>:<sayısal_fid>".
/// Önek yoksa veya aktif index'e aitse normal (aktif) veritabanı kullanılır.
fn split_fid(fid: &str) -> (Option<&str>, String) {
    if let Some((idx, real)) = fid.rsplit_once(':') {
        if !idx.is_empty() && !real.is_empty() && real.chars().all(|c| c.is_ascii_digit()) {
            return (Some(idx), real.to_string());
        }
    }
    (None, fid.trim().to_string())
}

fn resolve_fid_target_ex(
    state: &AppState,
    fid: &str,
) -> Result<(Arc<IndexDb>, String, Option<String>), String> {
    let (key, real) = split_fid(fid);
    let active = state.current();
    match key {
        Some(idx_id) if idx_id != active.index_id => {
            let db_path = { state.registry_lock().db_path_for(idx_id) };
            let Some(db_path) = db_path else {
                return Err("Bu belge, silinmiş bir index'e ait.".to_string());
            };
            if !db_path.exists() {
                return Err("Bu belge, silinmiş bir index'e ait.".to_string());
            }
            let db = Arc::new(IndexDb::open(db_path)?);
            Ok((db, real, Some(idx_id.to_string())))
        }
        _ => Ok((Arc::clone(&active.db), real, None)),
    }
}

fn resolve_fid_target(state: &AppState, fid: &str) -> Result<(Arc<IndexDb>, String), String> {
    let (db, real, _) = resolve_fid_target_ex(state, fid)?;
    Ok((db, real))
}

/// Uygulama ayarlarını diğer tüm index veritabanlarına da yazar (ayarlar ortaktır).
fn propagate_settings(state: &AppState, settings: &AppSettings, skip_id: &str) {
    let targets: Vec<PathBuf> = {
        let reg = state.registry_lock();
        reg.entries()
            .iter()
            .filter(|e| e.id != skip_id)
            .filter_map(|e| reg.db_path_for(&e.id))
            .filter(|p| p.exists())
            .collect()
    };
    for db_path in targets {
        if let Ok(db) = IndexDb::open(db_path) {
            let _ = db.update_settings(settings);
            db.checkpoint_wal();
        }
    }
}

fn list_indexes_inner(state: &AppState) -> Vec<IndexInfo> {
    let session = state.current();
    let stats = session.db.get_stats().ok();
    let mut reg = state.registry_lock();
    if let Some((files, bytes, _)) = stats {
        reg.update_stats(&session.index_id, files.max(0) as u64, bytes.max(0) as u64);
    }
    reg.info_list(&session.index_id)
}

/// Eski oturumu kapatıp yeni index oturumunu açar. Hata olursa eski index'i geri açar.
fn perform_switch(
    app: &tauri::AppHandle,
    state: &AppState,
    target_id: &str,
) -> Result<(), String> {
    let old = state.current();
    if old.index_id == target_id {
        return Ok(());
    }
    let Some(db_path) = state.registry_lock().db_path_for(target_id) else {
        return Err("Index bulunamadı.".to_string());
    };
    crate::append_log(&format!(
        "Index değiştiriliyor: {} -> {}",
        old.index_id, target_id
    ));
    cancel_all_inflight_searches(state);

    // Eski oturumu düzgünce kapat: aramalar/eşitleme iptal, izleme/zamanlayıcı/HTTP durur.
    let idle = old.shutdown(SHUTDOWN_TIMEOUT);
    if !idle {
        crate::append_log("Uyarı: eski index oturumu zaman aşımı içinde tamamen kapanmadı.");
    }

    let new_session = match open_session(app, target_id, db_path) {
        Ok(s) => s,
        Err(e) => {
            // Yeni index açılamadı: eski index'i yeniden açıp mevcut durumu korumaya çalış.
            if let Some(p) = state.registry_lock().db_path_for(&old.index_id) {
                if let Ok(restored) = open_session(app, &old.index_id, p) {
                    *state.session.write().unwrap_or_else(|e| e.into_inner()) = restored;
                }
            }
            return Err(format!("Index açılamadı: {e}"));
        }
    };

    *state.session.write().unwrap_or_else(|e| e.into_inner()) = new_session;
    state.registry_lock().activate(target_id)?;
    drop(old);
    Ok(())
}

#[tauri::command]
pub fn list_indexes(state: State<'_, AppState>) -> Result<Vec<IndexInfo>, String> {
    Ok(list_indexes_inner(&state))
}

#[tauri::command]
pub async fn switch_index(
    app: tauri::AppHandle,
    id: String,
) -> Result<Vec<IndexInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let _guard = state.switch_lock.lock().unwrap_or_else(|e| e.into_inner());
        if state.registry_lock().get(&id).is_none() {
            return Err("Index bulunamadı.".to_string());
        }
        perform_switch(&app, &state, &id)?;
        Ok(list_indexes_inner(&state))
    })
    .await
    .map_err(|e| format!("Index değiştirme görevi hatası: {e}"))?
}

#[tauri::command]
pub async fn create_index(
    app: tauri::AppHandle,
    name: String,
) -> Result<Vec<IndexInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || {
    let state = app.state::<AppState>();
    let _guard = state.switch_lock.lock().unwrap_or_else(|e| e.into_inner());
    let entry = { state.registry_lock().create(&name)? };
    let Some(db_path) = state.registry_lock().db_path_for(&entry.id) else {
        state.registry_lock().remove(&entry.id);
        return Err("Yeni index yolu oluşturulamadı.".to_string());
    };
    let index_dir = state.data_dir.join("indexes").join(&entry.id);

    // Yeni index mevcut ayarlarla başlasın.
    let current_settings = state.current().db.get_settings().unwrap_or_default();
    let seed_result = (|| -> Result<(), String> {
        std::fs::create_dir_all(&index_dir)
            .map_err(|e| format!("Index klasörü oluşturulamadı: {e}"))?;
        let db = IndexDb::open(db_path.clone())?;
        db.update_settings(&current_settings)?;
        db.checkpoint_wal();
        Ok(())
    })();
    if let Err(e) = seed_result {
        state.registry_lock().remove(&entry.id);
        let _ = std::fs::remove_dir_all(&index_dir);
        return Err(format!("Yeni index oluşturulamadı: {e}"));
    }

    if let Err(e) = perform_switch(&app, &state, &entry.id) {
        // Eski index'e geri dönüldü; yeni boş index kaydını ve klasörünü temizle.
        state.registry_lock().remove(&entry.id);
        let _ = std::fs::remove_dir_all(&index_dir);
        return Err(e);
    }
    Ok(list_indexes_inner(&state))
    })
    .await
    .map_err(|e| format!("Index oluşturma görevi hatası: {e}"))?
}

#[tauri::command]
pub async fn delete_index(
    app: tauri::AppHandle,
    id: String,
) -> Result<Vec<IndexInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || {
    let state = app.state::<AppState>();
    let _guard = state.switch_lock.lock().unwrap_or_else(|e| e.into_inner());
    let dir = {
        let reg = state.registry_lock();
        if reg.get(&id).is_none() {
            return Err("Index bulunamadı.".to_string());
        }
        reg.index_dir(&id)
    };
    // Bu index üzerinde süren ("Tüm indexler" kapsamındaki) aramaları iptal et.
    cancel_all_inflight_searches(&state);
    let active_id = state.current().index_id.clone();
    let mut renamed_old: Option<(String, String)> = None;
    let mut created_fresh: Option<String> = None;

    if active_id == id {
        // Başka bir index varsa en son kullanılana geç; yoksa yeni boş "Genel" oluştur.
        let other = {
            let reg = state.registry_lock();
            reg.entries()
                .iter()
                .filter(|e| e.id != id)
                .max_by_key(|e| e.last_used_at)
                .map(|e| e.id.clone())
        };
        let target_id = match other {
            Some(t) => t,
            None => {
                let settings = state.current().db.get_settings().unwrap_or_default();
                let fresh = {
                    let mut reg = state.registry_lock();
                    let old_name = reg.get(&id).map(|e| e.name.clone()).unwrap_or_default();
                    if old_name.eq_ignore_ascii_case(DEFAULT_INDEX_NAME) {
                        let _ = reg.force_rename(&id, "Genel (siliniyor)");
                        renamed_old = Some((id.clone(), old_name));
                    }
                    reg.create(DEFAULT_INDEX_NAME)?
                };
                if let Some(p) = state.registry_lock().db_path_for(&fresh.id) {
                    if let Ok(db) = IndexDb::open(p) {
                        let _ = db.update_settings(&settings);
                        db.checkpoint_wal();
                    }
                }
                created_fresh = Some(fresh.id.clone());
                fresh.id
            }
        };
        if let Err(e) = perform_switch(&app, &state, &target_id) {
            // Geçici değişiklikleri geri al.
            let mut reg = state.registry_lock();
            if let Some((old_id, old_name)) = renamed_old.take() {
                let _ = reg.force_rename(&old_id, &old_name);
            }
            if let Some(fresh_id) = created_fresh.take() {
                reg.remove(&fresh_id);
                drop(reg);
                let _ = std::fs::remove_dir_all(state.data_dir.join("indexes").join(&fresh_id));
            }
            return Err(e);
        }
    }

    // Klasörü sil (kısa süreli dosya kilidi kalıntısına karşı birkaç deneme).
    let mut last_err = String::new();
    let mut removed = false;
    if dir.exists() {
        for _ in 0..25 {
            match std::fs::remove_dir_all(&dir) {
                Ok(_) => {
                    removed = true;
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    removed = true;
                    break;
                }
                Err(e) => {
                    last_err = e.to_string();
                    std::thread::sleep(Duration::from_millis(150));
                }
            }
        }
    } else {
        removed = true;
    }
    if !removed {
        if let Some((old_id, old_name)) = renamed_old {
            let _ = state.registry_lock().force_rename(&old_id, &old_name);
        }
        return Err(format!(
            "Index'in dosyaları silinemedi (bazı dosyalar hâlâ kullanımda olabilir): {last_err}. Kayıt korundu; kısa süre sonra tekrar deneyin."
        ));
    }
    state.registry_lock().remove(&id);
    Ok(list_indexes_inner(&state))
    })
    .await
    .map_err(|e| format!("Index silme görevi hatası: {e}"))?
}

// ---------------------------------------------------------------------------
// "Tüm indexlerde ara" desteği
// ---------------------------------------------------------------------------

fn sort_merged_records(records: &mut [SearchResultRecord], sort_by: Option<&str>) {
    use std::cmp::Ordering as O;
    fn cmp_lower(a: &str, b: &str) -> O {
        a.to_lowercase().cmp(&b.to_lowercase())
    }
    fn score_desc(a: &SearchResultRecord, b: &SearchResultRecord) -> O {
        b.score.partial_cmp(&a.score).unwrap_or(O::Equal)
    }
    records.sort_by(|a, b| {
        let primary = match sort_by {
            Some("mtime_desc") => b
                .last_modify
                .cmp(&a.last_modify)
                .then_with(|| score_desc(a, b)),
            Some("mtime_asc") => a
                .last_modify
                .cmp(&b.last_modify)
                .then_with(|| score_desc(a, b)),
            Some("size_desc") => b.size.cmp(&a.size).then_with(|| score_desc(a, b)),
            Some("size_asc") => a.size.cmp(&b.size).then_with(|| score_desc(a, b)),
            Some("name_asc") => cmp_lower(&a.name, &b.name),
            Some("name_desc") => cmp_lower(&b.name, &a.name),
            Some("ext_asc") => {
                cmp_lower(&a.ext, &b.ext).then_with(|| cmp_lower(&a.name, &b.name))
            }
            Some("ext_desc") => {
                cmp_lower(&b.ext, &a.ext).then_with(|| cmp_lower(&a.name, &b.name))
            }
            Some("path_asc") => {
                cmp_lower(&a.dir, &b.dir).then_with(|| cmp_lower(&a.name, &b.name))
            }
            Some("path_desc") => {
                cmp_lower(&b.dir, &a.dir).then_with(|| cmp_lower(&a.name, &b.name))
            }
            _ => score_desc(a, b).then_with(|| b.last_modify.cmp(&a.last_modify)),
        };
        primary
            .then_with(|| a.index_id.cmp(&b.index_id))
            .then_with(|| a.fid.cmp(&b.fid))
            .then_with(|| a.file.cmp(&b.file))
    });
}

fn run_scoped_search(state: &AppState, request: &SearchRequest) -> Result<SearchResponse, String> {
    if request.index_scope.as_deref() != Some("all") {
        return state.db().search(request);
    }

    let started = Instant::now();
    let epoch = state.all_search_epoch.load(Ordering::SeqCst);
    let session_id = request
        .session_id
        .clone()
        .unwrap_or_else(|| "default".to_string());
    let request_id = request.request_id.unwrap_or(1);
    let offset = request.offset;
    let limit = request.limit.max(1);
    let needed = offset.saturating_add(limit);
    let active = state.current();
    let targets: Vec<(String, String, PathBuf)> = {
        let reg = state.registry_lock();
        reg.entries()
            .iter()
            .filter_map(|e| reg.db_path_for(&e.id).map(|p| (e.id.clone(), e.name.clone(), p)))
            .collect()
    };

    let mut merged: Vec<SearchResultRecord> = Vec::new();
    let mut total_hits = 0usize;
    let mut category_counts: HashMap<String, usize> = HashMap::new();
    let mut fts_query = String::new();
    let mut parsed_terms: Vec<String> = Vec::new();
    let mut query_error: Option<String> = None;
    let mut cancelled = false;

    for (idx_id, idx_name, db_path) in targets {
        if state.all_search_epoch.load(Ordering::SeqCst) != epoch {
            cancelled = true;
            break;
        }
        let is_active = idx_id == active.index_id;
        let db: Arc<IndexDb> = if is_active {
            Arc::clone(&active.db)
        } else {
            if !db_path.exists() {
                continue;
            }
            match IndexDb::open(db_path) {
                Ok(d) => {
                    let arc = Arc::new(d);
                    state
                        .extra_search_dbs
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((idx_id.clone(), Arc::clone(&arc)));
                    arc
                }
                Err(e) => {
                    if query_error.is_none() {
                        query_error = Some(format!("{idx_name}: {e}"));
                    }
                    continue;
                }
            }
        };

        let mut chunk_offset = 0usize;
        let mut db_total: Option<usize> = None;
        loop {
            if state.all_search_epoch.load(Ordering::SeqCst) != epoch {
                cancelled = true;
                break;
            }
            let want = (needed - chunk_offset).min(500);
            if want == 0 {
                break;
            }
            let mut sub = request.clone();
            sub.offset = chunk_offset;
            sub.limit = want;
            sub.index_scope = None;
            sub.record_history = request.record_history && chunk_offset == 0;
            match db.search(&sub) {
                Ok(mut resp) => {
                    if resp.cancelled {
                        cancelled = true;
                    }
                    if db_total.is_none() {
                        db_total = Some(resp.total_hits);
                        total_hits = total_hits.saturating_add(resp.total_hits);
                        for (k, v) in resp.category_counts.drain() {
                            *category_counts.entry(k).or_insert(0) += v;
                        }
                        if fts_query.is_empty() {
                            fts_query = resp.fts_query.clone();
                        }
                        if parsed_terms.is_empty() {
                            parsed_terms = resp.parsed_terms.clone();
                        }
                        if query_error.is_none() && resp.query_error.is_some() {
                            query_error = resp.query_error.clone();
                        }
                    }
                    let got = resp.records.len();
                    for mut rec in resp.records {
                        rec.fid = format!("{idx_id}:{}", rec.fid);
                        rec.index_id = Some(idx_id.clone());
                        rec.index_name = Some(idx_name.clone());
                        merged.push(rec);
                    }
                    chunk_offset += got;
                    if got == 0 || got < want || chunk_offset >= needed {
                        break;
                    }
                    if let Some(t) = db_total {
                        if chunk_offset >= t {
                            break;
                        }
                    }
                }
                Err(e) => {
                    if query_error.is_none() {
                        query_error = Some(format!("{idx_name}: {e}"));
                    }
                    break;
                }
            }
        }

        if !is_active {
            let mut extras = state
                .extra_search_dbs
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            extras.retain(|(id, _)| id != &idx_id);
        }
        if cancelled {
            break;
        }
    }

    sort_merged_records(&mut merged, request.sort_by.as_deref());
    let records: Vec<SearchResultRecord> = merged.into_iter().skip(offset).take(limit).collect();
    let elapsed_ms = started.elapsed().as_millis() as u64;

    Ok(SearchResponse {
        session_id,
        request_id,
        total_hits,
        elapsed_ms,
        records,
        fts_query,
        parsed_terms,
        query_error,
        cancelled,
        category_counts,
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfPagePreview {
    pub data_url: String,
    pub page_index: u32,
    pub page_count: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeExportResult {
    pub merged_count: usize,
    pub skipped_files: Vec<String>,
    pub md_path: Option<String>,
    pub pdf_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveInfo {
    pub letter: String,
    pub path: String,
    pub label: String,
    pub drive_type: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

#[cfg(windows)]
#[allow(non_snake_case)]
mod drive_ffi {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetDriveTypeW(lp_root_path_name: *const u16) -> u32;
        pub fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
        pub fn GetVolumeInformationW(
            lp_root_path_name: *const u16,
            lp_volume_name_buffer: *mut u16,
            n_volume_name_size: u32,
            lp_volume_serial_number: *mut u32,
            lp_maximum_component_length: *mut u32,
            lp_file_system_flags: *mut u32,
            lp_file_system_name_buffer: *mut u16,
            n_file_system_name_size: u32,
        ) -> i32;
    }
}

/// Bilgisayarda bağlı olan tüm sürücüleri (C:, D:, E:, F:, G: ...) döndürür.
#[tauri::command]
pub fn list_system_drives() -> Result<Vec<DriveInfo>, String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;

        let mut drives = Vec::new();
        for letter in b'A'..=b'Z' {
            let ch = letter as char;
            let root = format!("{ch}:\\");
            if !Path::new(&root).exists() {
                continue;
            }
            let wide: Vec<u16> = std::ffi::OsStr::new(&root)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let dtype = unsafe { drive_ffi::GetDriveTypeW(wide.as_ptr()) };
            let drive_type = match dtype {
                2 => "removable",
                3 => "fixed",
                4 => "network",
                5 => "cdrom",
                6 => "ramdisk",
                _ => "other",
            };
            let mut free_avail = 0u64;
            let mut total = 0u64;
            let mut total_free = 0u64;
            let ok_space = unsafe {
                drive_ffi::GetDiskFreeSpaceExW(
                    wide.as_ptr(),
                    &mut free_avail,
                    &mut total,
                    &mut total_free,
                )
            };
            if ok_space == 0 || total == 0 {
                // Hazır olmayan (boş CD sürücüsü gibi) sürücüleri listeleme
                continue;
            }
            let mut label_buf = [0u16; 261];
            let mut serial = 0u32;
            let mut max_comp = 0u32;
            let mut flags = 0u32;
            let mut fs_buf = [0u16; 32];
            let ok_label = unsafe {
                drive_ffi::GetVolumeInformationW(
                    wide.as_ptr(),
                    label_buf.as_mut_ptr(),
                    label_buf.len() as u32,
                    &mut serial,
                    &mut max_comp,
                    &mut flags,
                    fs_buf.as_mut_ptr(),
                    fs_buf.len() as u32,
                )
            };
            let label = if ok_label != 0 {
                let end = label_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(label_buf.len());
                String::from_utf16_lossy(&label_buf[..end])
                    .trim()
                    .to_string()
            } else {
                String::new()
            };
            drives.push(DriveInfo {
                letter: format!("{ch}:"),
                path: root,
                label,
                drive_type: drive_type.to_string(),
                total_bytes: total,
                free_bytes: free_avail,
            });
        }
        Ok(drives)
    }
    #[cfg(not(windows))]
    {
        let root = "/".to_string();
        Ok(vec![DriveInfo {
            letter: "/".to_string(),
            path: root.clone(),
            label: String::new(),
            drive_type: "fixed".to_string(),
            total_bytes: 0,
            free_bytes: 0,
        }])
    }
}

pub fn apply_windows_startup(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let run_key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        // Clean legacy Anytext entry regardless
        let _ = std::process::Command::new("reg.exe")
            .args(["delete", run_key, "/v", "Anytext", "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let val = format!("\"{}\" --minimized", exe.display());
            let out = std::process::Command::new("reg.exe")
                .args([
                    "add", run_key, "/v", "MimoScan", "/t", "REG_SZ", "/d", &val, "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Başlangıç kaydı yazılamadı: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
        } else {
            let _ = std::process::Command::new("reg.exe")
                .args(["delete", run_key, "/v", "MimoScan", "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Ok(())
    }
}

#[tauri::command]
pub fn is_search_engine_started(state: State<'_, AppState>) -> Result<EngineStatus, String> {
    let session = state.current();
    let db = &session.db;
    let (indexed_files, total_bytes, root_count) = db.get_stats()?;
    let settings = db.get_settings().unwrap_or_default();
    let db_path = db.db_path().to_string_lossy().to_string();
    let db_dir = db
        .db_path()
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let (http_api_running, http_api_url, http_lan_url) = session.http_api.is_running();
    let detected_lan_ips = mimoscan_engine::http_api::list_lan_ips();
    let detected_lan_ip = detected_lan_ips.first().cloned().unwrap_or_default();

    Ok(EngineStatus {
        started: true,
        version: env!("CARGO_PKG_VERSION").to_string(),
        db_path,
        db_dir,
        indexed_files,
        total_bytes,
        db_file_bytes: db.get_db_file_size(),
        root_count,
        watcher_active: session.indexer.is_watcher_active(),
        ocr_enabled: settings.ocr_enabled,
        ocr_engine: settings.ocr_engine,
        http_api_running,
        http_api_url,
        http_lan_url,
        detected_lan_ip,
        detected_lan_ips,
        available_ocr_engines: detect_ocr_engines(),
        progress: session.indexer.progress_snapshot(),
    })
}

#[tauri::command]
pub async fn search(
    app: tauri::AppHandle,
    request: SearchRequest,
) -> Result<SearchResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        run_scoped_search(&state, &request)
    })
    .await
    .map_err(|e| format!("Arama görevi hatası: {e}"))?
}

#[tauri::command]
pub async fn get_result(
    app: tauri::AppHandle,
    request: SearchRequest,
) -> Result<SearchResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        run_scoped_search(&state, &request)
    })
    .await
    .map_err(|e| format!("Arama görevi hatası: {e}"))?
}

#[tauri::command]
pub async fn get_fragment(
    state: State<'_, AppState>,
    fid: String,
    query: String,
    limit: Option<usize>,
    use_regex: Option<bool>,
) -> Result<GetFragmentResponse, String> {
    let (db, real_fid) = resolve_fid_target(&state, &fid)?;
    tauri::async_runtime::spawn_blocking(move || {
        db.get_fragments(
            &real_fid,
            &query,
            limit.unwrap_or(5),
            use_regex.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| format!("Fragment görevi hatası: {e}"))?
}

#[tauri::command]
pub async fn get_fragment_all(
    state: State<'_, AppState>,
    fid: String,
    query: String,
    limit: Option<usize>,
    use_regex: Option<bool>,
) -> Result<GetFragmentResponse, String> {
    let (db, real_fid) = resolve_fid_target(&state, &fid)?;
    tauri::async_runtime::spawn_blocking(move || {
        db.get_fragments(
            &real_fid,
            &query,
            limit.unwrap_or(150),
            use_regex.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| format!("Fragment görevi hatası: {e}"))?
}

#[tauri::command]
pub async fn get_raw_text_by_fid(
    state: State<'_, AppState>,
    fid: String,
) -> Result<RawTextResponse, String> {
    let (db, real_fid) = resolve_fid_target(&state, &fid)?;
    tauri::async_runtime::spawn_blocking(move || db.get_raw_text_by_fid(&real_fid))
        .await
        .map_err(|e| format!("Önizleme görevi hatası: {e}"))?
}

#[tauri::command]
pub async fn get_text_window(
    state: State<'_, AppState>,
    fid: String,
    start_line: usize,
    line_count: usize,
) -> Result<TextWindowResponse, String> {
    let (db, real_fid) = resolve_fid_target(&state, &fid)?;
    tauri::async_runtime::spawn_blocking(move || {
        db.get_text_window(&real_fid, start_line, line_count)
    })
    .await
    .map_err(|e| format!("Metin penceresi görevi hatası: {e}"))?
}

#[tauri::command]
pub fn reindex_single_file(state: State<'_, AppState>, fid: String) -> Result<bool, String> {
    let (db, real_fid, inactive_id) = resolve_fid_target_ex(&state, &fid)?;
    match inactive_id {
        None => state.indexer().reindex_single_file(&real_fid),
        Some(_) => IndexerService::new(db).reindex_single_file(&real_fid),
    }
}

#[tauri::command]
pub fn sync_index(state: State<'_, AppState>, target_root: Option<String>) -> Result<bool, String> {
    Ok(state.indexer().start_background_sync(target_root))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RebuildResult {
    pub cleared_files: i64,
    pub safety_backup_path: Option<String>,
    pub sync_started: bool,
    pub duration_ms: u64,
}

#[tauri::command]
pub async fn validate_index_backup(
    path: String,
) -> Result<mimoscan_engine::db::maintenance::BackupInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        mimoscan_engine::db::maintenance::validate_backup_file(Path::new(&path))
    })
    .await
    .map_err(|e| format!("Yedek doğrulama görevi hatası: {e}"))?
}

#[tauri::command]
pub async fn restore_index_from(
    state: State<'_, AppState>,
    path: String,
) -> Result<mimoscan_engine::db::maintenance::RestoreResult, String> {
    let session = state.current();
    let indexer = Arc::clone(&session.indexer);
    let db = Arc::clone(&session.db);
    tauri::async_runtime::spawn_blocking(move || {
        if indexer.is_syncing() {
            return Err(
                "İndeksleme sürerken geri yükleme yapılamaz. Lütfen önce indekslemeyi iptal edin."
                    .to_string(),
            );
        }
        indexer.stop_watcher();
        let result = db.restore_from_backup(Path::new(&path));
        let _ = indexer.restart_watcher();
        result
    })
    .await
    .map_err(|e| format!("Geri yükleme görevi hatası: {e}"))?
}

#[tauri::command]
pub async fn rebuild_index(state: State<'_, AppState>) -> Result<RebuildResult, String> {
    let session = state.current();
    let indexer = Arc::clone(&session.indexer);
    let db = Arc::clone(&session.db);
    tauri::async_runtime::spawn_blocking(move || {
        if indexer.is_syncing() {
            return Err(
                "İndeksleme sürerken yeniden oluşturulamaz. Lütfen önce indekslemeyi iptal edin."
                    .to_string(),
            );
        }
        let started = std::time::Instant::now();
        indexer.stop_watcher();
        let clear_res = db.clear_indexed_data();
        let _ = indexer.restart_watcher();
        let clear = clear_res?;
        let sync_started = indexer.start_background_sync(None);
        Ok(RebuildResult {
            cleared_files: clear.cleared_files,
            safety_backup_path: clear.safety_backup_path,
            sync_started,
            duration_ms: started.elapsed().as_millis() as u64,
        })
    })
    .await
    .map_err(|e| format!("Yeniden oluşturma görevi hatası: {e}"))?
}

#[tauri::command]
pub async fn preview_index_scan(
    state: State<'_, AppState>,
    target_root: Option<String>,
) -> Result<mimoscan_engine::scan_preview::ScanPreviewReport, String> {
    let indexer = state.indexer();
    tauri::async_runtime::spawn_blocking(move || indexer.run_scan_preview(target_root.as_deref()))
        .await
        .map_err(|e| format!("Tarama önizleme görevi hatası: {e}"))?
}

#[tauri::command]
pub fn cancel_scan_preview(state: State<'_, AppState>) {
    state.indexer().cancel_scan_preview();
}

#[tauri::command]
pub fn cancel_search(state: State<'_, AppState>) {
    cancel_all_inflight_searches(&state);
    state.db().cancel_active_searches();
}

#[tauri::command]
pub async fn check_index_integrity(
    state: State<'_, AppState>,
) -> Result<mimoscan_engine::db::maintenance::IntegrityReport, String> {
    let db = state.db();
    tauri::async_runtime::spawn_blocking(move || db.check_integrity())
        .await
        .map_err(|e| format!("Bütünlük kontrolü hatası: {e}"))?
}

#[tauri::command]
pub async fn optimize_index(
    state: State<'_, AppState>,
) -> Result<mimoscan_engine::db::maintenance::OptimizeResult, String> {
    let db = state.db();
    tauri::async_runtime::spawn_blocking(move || db.optimize_index())
        .await
        .map_err(|e| format!("Optimize görevi hatası: {e}"))?
}

#[tauri::command]
pub async fn backup_index_to(
    state: State<'_, AppState>,
    path: String,
) -> Result<mimoscan_engine::db::maintenance::BackupResult, String> {
    if path.trim().is_empty() {
        return Err("Yedek dosya yolu boş olamaz.".to_string());
    }
    let db = state.db();
    tauri::async_runtime::spawn_blocking(move || db.backup_to(Path::new(&path)))
        .await
        .map_err(|e| format!("Yedekleme görevi hatası: {e}"))?
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackResult {
    pub cancelled: bool,
    pub removed_roots: usize,
    pub removed_files: usize,
}

#[tauri::command]
pub fn cancel_sync(state: State<'_, AppState>) -> Result<(), String> {
    state.indexer().cancel_sync();
    Ok(())
}

/// Devam eden indekslemeyi iptal eder, arka plan iş parçacığının durmasını bekler
/// ve istenirse bu işlem için eklenen sürücü köklerini + indekslenen dosyalarını geri alır.
#[tauri::command]
pub async fn cancel_sync_and_rollback(
    state: State<'_, AppState>,
    added_roots: Option<Vec<String>>,
    preserved_roots: Option<Vec<String>>,
) -> Result<RollbackResult, String> {
    let session = state.current();
    let indexer = Arc::clone(&session.indexer);
    let db = Arc::clone(&session.db);
    let added = added_roots.unwrap_or_default();
    let preserved = preserved_roots.unwrap_or_default();

    tauri::async_runtime::spawn_blocking(move || {
        indexer.cancel_sync();
        // Devam eden dosya (özellikle OCR) işleminin bitmesi için bekle (en fazla ~2 dk)
        let mut stopped = false;
        for _ in 0..2400 {
            if !indexer.is_syncing() {
                stopped = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if !stopped {
            return Err(
                "İptal isteği alındı ancak devam eden dosya işlemi hâlâ sürüyor. Lütfen kısa süre sonra tekrar deneyin."
                    .to_string(),
            );
        }

        let cancelled = indexer.was_last_sync_cancelled();
        if !cancelled {
            return Ok(RollbackResult {
                cancelled: false,
                removed_roots: 0,
                removed_files: 0,
            });
        }

        let (removed_roots, removed_files) = if added.is_empty() {
            (0, 0)
        } else {
            let res = db.rollback_added_roots(&added, &preserved)?;
            db.checkpoint_wal();
            res
        };

        Ok(RollbackResult {
            cancelled: true,
            removed_roots,
            removed_files,
        })
    })
    .await
    .map_err(|e| format!("İptal görevi hatası: {e}"))?
}

#[tauri::command]
pub fn get_index_logs(state: State<'_, AppState>) -> Result<Vec<IndexLogEntry>, String> {
    Ok(state.indexer().get_logs())
}

#[tauri::command]
pub fn clear_index_logs(state: State<'_, AppState>) -> Result<(), String> {
    state.indexer().clear_logs();
    Ok(())
}

#[tauri::command]
pub fn list_index_roots(state: State<'_, AppState>) -> Result<Vec<IndexRoot>, String> {
    state.db().list_roots()
}

#[tauri::command]
pub fn add_index_root(
    state: State<'_, AppState>,
    path: String,
    sync_now: Option<bool>,
) -> Result<IndexRoot, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() || !Path::new(trimmed).exists() {
        return Err("Seçilen klasör bulunamadı.".to_string());
    }
    let root = state.db().add_root(trimmed)?;
    let indexer = state.indexer();
    let _ = indexer.restart_watcher();
    if sync_now.unwrap_or(true) {
        indexer.start_background_sync(Some(root.path.clone()));
    }
    Ok(root)
}

#[tauri::command]
pub fn remove_index_root(state: State<'_, AppState>, id: i64) -> Result<usize, String> {
    let removed = state.db().remove_root(id)?;
    let _ = state.indexer().restart_watcher();
    Ok(removed)
}

#[tauri::command]
pub fn toggle_index_root(state: State<'_, AppState>, id: i64, enabled: bool) -> Result<(), String> {
    state.db().toggle_root(id, enabled)?;
    let _ = state.indexer().restart_watcher();
    Ok(())
}

#[tauri::command]
pub fn get_search_suggestions(
    state: State<'_, AppState>,
    prefix: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<mimoscan_engine::models::SearchSuggestion>, String> {
    state
        .db()
        .get_search_suggestions(prefix.as_deref().unwrap_or(""), limit.unwrap_or(8))
}

#[tauri::command]
pub fn get_search_history(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<SearchHistoryItem>, String> {
    state.db().get_search_history(limit.unwrap_or(20))
}

#[tauri::command]
pub fn clear_search_history(state: State<'_, AppState>) -> Result<(), String> {
    state.db().clear_search_history()
}

#[tauri::command]
pub fn list_saved_searches(state: State<'_, AppState>) -> Result<Vec<SavedSearch>, String> {
    state.db().list_saved_searches()
}

#[tauri::command]
pub fn save_search(state: State<'_, AppState>, item: SavedSearch) -> Result<SavedSearch, String> {
    state.db().save_search(&item)
}

#[tauri::command]
pub fn delete_saved_search(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    state.db().delete_saved_search(id)
}

#[tauri::command]
pub fn set_ui_language(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    lang: String,
) -> Result<(), String> {
    let lang = if lang == "en" { "en" } else { "tr" };
    let session = state.current();
    let mut settings = session.db.get_settings()?;
    if settings.ui_language != lang {
        settings.ui_language = lang.to_string();
        session.db.update_settings(&settings)?;
        propagate_settings(&state, &settings, &session.index_id);
    }
    crate::rebuild_tray_menu(&app, lang)
}

#[tauri::command]
pub fn test_exclusion_rule(
    path: String,
    settings: AppSettings,
) -> Result<mimoscan_engine::extractor::RuleTestResult, String> {
    Ok(test_path_against_settings(&path, &settings))
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state.db().get_settings()
}

#[tauri::command]
pub fn update_settings(state: State<'_, AppState>, settings: AppSettings) -> Result<(), String> {
    mimoscan_engine::http_api::validate_http_config(
        settings.http_api_enabled,
        settings.http_bind_all,
        &settings.http_access_token,
    )?;
    let session = state.current();
    session.db.update_settings(&settings)?;
    propagate_settings(&state, &settings, &session.index_id);
    GLOBAL_HOTKEY_ENABLED.store(settings.global_hotkey_enabled, Ordering::Relaxed);
    let _ = session.indexer.restart_watcher();
    session.http_api.restart(
        settings.http_api_enabled,
        settings.http_api_port,
        settings.http_bind_all,
        settings.http_access_token.clone(),
    )?;
    apply_windows_startup(settings.launch_on_windows_startup)?;
    Ok(())
}

#[tauri::command]
pub async fn get_index_stats_report(
    state: State<'_, AppState>,
    status_filter: Option<String>,
    search_filter: Option<String>,
    limit: Option<usize>,
) -> Result<IndexStatsReport, String> {
    let db = state.db();
    tauri::async_runtime::spawn_blocking(move || {
        db.get_index_stats_report(
            status_filter.as_deref(),
            search_filter.as_deref(),
            limit.unwrap_or(600),
        )
    })
    .await
    .map_err(|e| format!("İstatistik görevi hatası: {e}"))?
}

#[tauri::command]
pub async fn open_firewall_port(port: u16) -> Result<String, String> {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::os::windows::process::CommandExt;
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let rule_name = format!("MimoScan Web Server (TCP-{port})");
        let _ = std::process::Command::new("netsh")
            .args([
                "advfirewall",
                "firewall",
                "delete",
                "rule",
                &format!("name={rule_name}"),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        let args = format!(
            "advfirewall firewall add rule name=\"{rule_name}\" dir=in action=allow protocol=TCP localport={port} profile=any"
        );
        let op: Vec<u16> = OsStr::new("runas").encode_wide().chain(Some(0)).collect();
        let file: Vec<u16> = OsStr::new("netsh.exe")
            .encode_wide()
            .chain(Some(0))
            .collect();
        let params: Vec<u16> = OsStr::new(&args).encode_wide().chain(Some(0)).collect();

        let res = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR(params.as_ptr()),
                PCWSTR::null(),
                SW_HIDE,
            )
        };
        if (res.0 as isize) <= 32 {
            return Err(
                "Güvenlik duvarı izni verilemedi veya yönetici onayı reddedildi.".to_string(),
            );
        }
        Ok(format!(
            "TCP {port} portu Windows Güvenlik Duvarı'nda açıldı ({rule_name})."
        ))
    }
    #[cfg(not(windows))]
    {
        let _ = port;
        Ok("Windows dışı sistemde otomatik kural atlandı.".to_string())
    }
}

#[tauri::command]
pub fn export_results(
    path: String,
    query: String,
    records: Vec<SearchResultRecord>,
    format: String,
) -> Result<usize, String> {
    let content = format_export_report(&query, &records, &format);
    std::fs::write(&path, content).map_err(|e| format!("Rapor yazılamadı: {e}"))?;
    Ok(records.len())
}

#[tauri::command]
pub fn export_matching_snippets(
    state: State<'_, AppState>,
    path: String,
    fids: Vec<String>,
    query: String,
    use_regex: Option<bool>,
) -> Result<usize, String> {
    let active = state.current();
    // fid'leri ait oldukları index'e göre grupla (Tüm indexler kapsamında karışık olabilir).
    // Anahtar: None = aktif index, Some(index_id) = pasif index.
    let mut groups: Vec<(Option<String>, Vec<String>)> = Vec::new();
    for fid in &fids {
        let (key, real) = split_fid(fid);
        let group_key = match key {
            Some(id) if id != active.index_id => Some(id.to_string()),
            _ => None,
        };
        if let Some((_, list)) = groups.iter_mut().find(|(k, _)| *k == group_key) {
            list.push(real);
        } else {
            groups.push((group_key, vec![real]));
        }
    }

    let mut parts: Vec<String> = Vec::new();
    for (key, group) in groups {
        let db = match key {
            None => Arc::clone(&active.db),
            Some(id) => {
                let db_path = state
                    .registry_lock()
                    .db_path_for(&id)
                    .ok_or_else(|| format!("Index bulunamadı: {id}"))?;
                if !db_path.exists() {
                    return Err("Bu belge, silinmiş bir index'e ait.".to_string());
                }
                Arc::new(IndexDb::open(db_path)?)
            }
        };
        parts.push(db.export_matching_snippets_text(
            &group,
            &query,
            use_regex.unwrap_or(false),
        )?);
    }
    let report = parts.join("\n\n");
    std::fs::write(&path, report).map_err(|e| format!("Eşleşme raporu yazılamadı: {e}"))?;
    Ok(fids.len())
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn to_hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

#[tauri::command]
pub fn export_hashes_csv(path: String, paths: Vec<String>) -> Result<usize, String> {
    let mut csv = String::from("\u{FEFF}Dosya Adı,Tam Yol,Boyut (Byte),SHA-256,MD5\r\n");
    let mut count = 0usize;
    let mut buf = vec![0u8; 1024 * 1024];

    for raw_path in paths {
        let p = Path::new(&raw_path);
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();

        if !p.is_file() {
            csv.push_str(&format!(
                "{},{},0,DOSYA_BULUNAMADI,DOSYA_BULUNAMADI\r\n",
                csv_escape(&name),
                csv_escape(&raw_path)
            ));
            continue;
        }

        let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let Ok(mut f) = File::open(p) else {
            csv.push_str(&format!(
                "{},{},{},OKUNAMADI,OKUNAMADI\r\n",
                csv_escape(&name),
                csv_escape(&raw_path),
                size
            ));
            continue;
        };

        let mut sha = Sha256::new();
        let mut md = Md5::new();
        loop {
            match f.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    sha.update(&buf[..n]);
                    md.update(&buf[..n]);
                }
                Err(_) => break,
            }
        }
        let sha_hex = to_hex_lower(&sha.finalize());
        let md5_hex = to_hex_lower(&md.finalize());
        csv.push_str(&format!(
            "{},{},{},{},{}\r\n",
            csv_escape(&name),
            csv_escape(&raw_path),
            size,
            sha_hex,
            md5_hex
        ));
        count += 1;
    }

    std::fs::write(&path, csv).map_err(|e| format!("Hash CSV yazılamadı: {e}"))?;
    Ok(count)
}

fn is_code_like_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "rs" | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "py"
            | "go"
            | "java"
            | "c"
            | "cpp"
            | "cs"
            | "sql"
            | "json"
            | "yaml"
            | "yml"
            | "toml"
            | "xml"
            | "html"
            | "css"
            | "sh"
            | "ps1"
            | "csv"
            | "tsv"
    )
}

fn compact_doc_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blank_run = 0usize;
    for raw_line in s.replace('\r', "").lines() {
        let trimmed_end = raw_line.trim_end();
        if trimmed_end.is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            blank_run = 0;
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(trimmed_end);
        }
    }
    out.trim().to_string()
}

#[tauri::command]
pub async fn merge_files_to_markdown_and_pdf(
    state: State<'_, AppState>,
    paths: Vec<String>,
    md_path: Option<String>,
    pdf_path: Option<String>,
    doc_title: Option<String>,
) -> Result<MergeExportResult, String> {
    let db = state.db();
    tauri::async_runtime::spawn_blocking(move || {
        merge_files_to_markdown_and_pdf_sync(&db, paths, md_path, pdf_path, doc_title)
    })
    .await
    .map_err(|e| format!("Birleştirme görevi hatası: {e}"))?
}

fn merge_files_to_markdown_and_pdf_sync(
    db: &Arc<IndexDb>,
    paths: Vec<String>,
    md_path: Option<String>,
    pdf_path: Option<String>,
    doc_title: Option<String>,
) -> Result<MergeExportResult, String> {
    if paths.is_empty() {
        return Err("Birleştirilecek dosya seçilmedi.".to_string());
    }
    if md_path.is_none() && pdf_path.is_none() {
        return Err("En az bir çıktı formatı (Markdown veya PDF) seçin.".to_string());
    }

    let settings = db.get_settings().unwrap_or_default();
    let ocr_cfg = OcrConfig::from_settings(&settings);
    let mut merge_pdf_ocr = OcrConfig::from_settings(&settings);
    merge_pdf_ocr.enabled = true;
    merge_pdf_ocr.skip_scanned_pdf = false;
    let no_ocr = OcrConfig::off();
    let title = doc_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("MimoScan Birleştirilmiş Belge Paketi")
        .to_string();

    struct MergedDoc {
        idx: usize,
        name: String,
        path: String,
        ext: String,
        size: u64,
        encoding: String,
        text: String,
        original_pdf_bytes: Option<Vec<u8>>,
    }

    let mut sections: Vec<MergedDoc> = Vec::new();
    let mut skipped_files: Vec<String> = Vec::new();

    for raw in paths {
        let p = Path::new(&raw);
        if !p.is_file() {
            skipped_files.push(format!("{raw} (Dosya bulunamadı)"));
            continue;
        }
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| raw.clone());
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);

        if ext == "pdf" {
            let direct = extract_text_with_reason(p, 500 * 1024 * 1024, false, &no_ocr);
            let mut handled_pdf = false;
            if let ExtractionOutcome::Extracted(doc) = direct {
                let compacted = compact_doc_text(&doc.text);
                if !compacted.is_empty() {
                    let orig_bytes = std::fs::read(p).ok();
                    sections.push(MergedDoc {
                        idx: sections.len() + 1,
                        name: name.clone(),
                        path: raw.clone(),
                        ext: ext.clone(),
                        size,
                        encoding: doc.encoding,
                        text: compacted,
                        original_pdf_bytes: orig_bytes,
                    });
                    handled_pdf = true;
                }
            }
            if !handled_pdf {
                // Scanned or image-only PDF: force OCR pass
                match extract_text_with_reason(p, 500 * 1024 * 1024, false, &merge_pdf_ocr) {
                    ExtractionOutcome::Extracted(ocr_doc) => {
                        let compacted = compact_doc_text(&ocr_doc.text);
                        if !compacted.is_empty() {
                            sections.push(MergedDoc {
                                idx: sections.len() + 1,
                                name,
                                path: raw,
                                ext,
                                size,
                                encoding: ocr_doc.encoding,
                                text: compacted,
                                original_pdf_bytes: None,
                            });
                            continue;
                        }
                    }
                    ExtractionOutcome::Skipped(reason) | ExtractionOutcome::Error(reason) => {
                        if pdf_path.is_some() && md_path.is_none() {
                            if let Ok(orig_bytes) = std::fs::read(p) {
                                sections.push(MergedDoc {
                                    idx: sections.len() + 1,
                                    name,
                                    path: raw,
                                    ext,
                                    size,
                                    encoding: format!("Orijinal PDF ({reason})"),
                                    text: String::new(),
                                    original_pdf_bytes: Some(orig_bytes),
                                });
                                continue;
                            }
                        }
                        skipped_files.push(format!("{name} ({reason})"));
                        continue;
                    }
                }
                skipped_files.push(format!("{name} (PDF metni çıkarılamadı)"));
            }
            continue;
        }

        match extract_text_with_reason(p, 500 * 1024 * 1024, settings.index_archives, &ocr_cfg) {
            ExtractionOutcome::Extracted(doc) => {
                sections.push(MergedDoc {
                    idx: sections.len() + 1,
                    name,
                    path: raw,
                    ext,
                    size,
                    encoding: doc.encoding,
                    text: compact_doc_text(&doc.text),
                    original_pdf_bytes: None,
                });
            }
            ExtractionOutcome::Skipped(reason) | ExtractionOutcome::Error(reason) => {
                // Plain fallback for unknown small text files
                if size <= 10 * 1024 * 1024 {
                    if let Ok(bytes) = std::fs::read(p) {
                        if let Ok(txt) = std::str::from_utf8(&bytes) {
                            let compacted = compact_doc_text(txt);
                            if !compacted.is_empty() {
                                sections.push(MergedDoc {
                                    idx: sections.len() + 1,
                                    name,
                                    path: raw,
                                    ext,
                                    size,
                                    encoding: "UTF-8".to_string(),
                                    text: compacted,
                                    original_pdf_bytes: None,
                                });
                                continue;
                            }
                        }
                    }
                }
                skipped_files.push(format!("{name} ({reason})"));
            }
        }
    }

    if sections.is_empty() {
        return Err("Seçilen dosyaların hiçbirinden metin okunamadı.".to_string());
    }

    if let Some(ref mp) = md_path {
        let now_str = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
        let mut md = format!(
            "# {title}\n\n- **Oluşturulma:** {now_str}\n- **Toplam Belge:** {}\n\n## İçindekiler\n\n",
            sections.len()
        );
        for s in &sections {
            md.push_str(&format!("{}. **{}**\n", s.idx, s.name));
        }
        md.push_str("\n---\n\n");
        for s in &sections {
            if s.text.is_empty() {
                continue;
            }
            md.push_str(&format!(
                "## {}. {}\n\n- **Yol:** `{}`\n- **Boyut:** {} bayt | **Kodlama:** {}\n\n",
                s.idx, s.name, s.path, s.size, s.encoding
            ));
            if is_code_like_ext(&s.ext) {
                md.push_str(&format!("```{}\n{}\n```\n\n---\n\n", s.ext, s.text));
            } else {
                md.push_str(&s.text);
                md.push_str("\n\n---\n\n");
            }
        }
        std::fs::write(mp, md).map_err(|e| format!("Markdown yazılamadı: {e}"))?;
    }

    if let Some(ref pp) = pdf_path {
        let now_str = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
        let pdf_entries: Vec<mimoscan_engine::pdf_gen::MergePdfEntry<'_>> = sections
            .iter()
            .map(|s| {
                if let Some(ref orig_bytes) = s.original_pdf_bytes {
                    mimoscan_engine::pdf_gen::MergePdfEntry::OriginalPdf {
                        idx: s.idx,
                        name: &s.name,
                        bytes: orig_bytes.clone(),
                    }
                } else {
                    mimoscan_engine::pdf_gen::MergePdfEntry::Generated(
                        mimoscan_engine::pdf_gen::PdfSection {
                            idx: s.idx,
                            name: &s.name,
                            path: &s.path,
                            ext: &s.ext,
                            size: s.size,
                            encoding: &s.encoding,
                            is_code: is_code_like_ext(&s.ext),
                            text: &s.text,
                        },
                    )
                }
            })
            .collect();
        let pdf_bytes =
            mimoscan_engine::pdf_gen::merge_pdf_entries(&title, &now_str, &pdf_entries)?;
        std::fs::write(pp, pdf_bytes).map_err(|e| format!("PDF dosyası yazılamadı: {e}"))?;
    }

    Ok(MergeExportResult {
        merged_count: sections.len(),
        skipped_files,
        md_path,
        pdf_path,
    })
}

fn unique_dest_path(dest: &Path, src: &Path) -> Option<PathBuf> {
    let fname = src.file_name()?;
    let mut target = dest.join(fname);
    if target.exists() {
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".to_string());
        let ext = src
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let mut n = 2usize;
        while target.exists() && n < 1000 {
            target = dest.join(format!("{stem} ({n}){ext}"));
            n += 1;
        }
    }
    Some(target)
}

#[tauri::command]
pub fn copy_files_to_dir(paths: Vec<String>, dest_dir: String) -> Result<usize, String> {
    let dest = Path::new(&dest_dir);
    if !dest.exists() {
        std::fs::create_dir_all(dest).map_err(|e| format!("Hedef klasör oluşturulamadı: {e}"))?;
    }
    let mut copied = 0usize;
    for raw in paths {
        let src = Path::new(&raw);
        if !src.is_file() {
            continue;
        }
        let Some(target) = unique_dest_path(dest, src) else {
            continue;
        };
        if std::fs::copy(src, &target).is_ok() {
            copied += 1;
        }
    }
    Ok(copied)
}

#[tauri::command]
pub fn move_files_to_dir(
    state: State<'_, AppState>,
    paths: Vec<String>,
    dest_dir: String,
) -> Result<usize, String> {
    let dest = Path::new(&dest_dir);
    if !dest.exists() {
        std::fs::create_dir_all(dest).map_err(|e| format!("Hedef klasör oluşturulamadı: {e}"))?;
    }
    let mut moved = 0usize;
    let mut moved_paths: Vec<String> = Vec::new();
    for raw in paths {
        let src = Path::new(&raw);
        if !src.is_file() {
            continue;
        }
        let Some(target) = unique_dest_path(dest, src) else {
            continue;
        };
        if src == target {
            continue;
        }
        let ok = if std::fs::rename(src, &target).is_ok() {
            true
        } else if std::fs::copy(src, &target).is_ok() {
            let _ = std::fs::remove_file(src);
            true
        } else {
            false
        };
        if ok {
            moved_paths.push(raw);
            moved += 1;
        }
    }
    if !moved_paths.is_empty() {
        // Taşınan dosyalar hangi index'te kayıtlıysa oradan da düşür (aktif + pasif index'ler).
        let active = state.current();
        for raw in &moved_paths {
            let _ = active.db.delete_by_path(raw);
        }
        let others: Vec<PathBuf> = {
            let reg = state.registry_lock();
            reg.entries()
                .iter()
                .filter(|e| e.id != active.index_id)
                .filter_map(|e| reg.db_path_for(&e.id))
                .filter(|p| p.exists())
                .collect()
        };
        for db_path in others {
            if let Ok(db) = IndexDb::open(db_path) {
                for raw in &moved_paths {
                    let _ = db.delete_by_path(raw);
                }
                db.checkpoint_wal();
            }
        }
    }
    Ok(moved)
}

#[tauri::command]
pub fn create_desktop_shortcut() -> Result<String, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_dir = exe
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let exe_esc = exe.to_string_lossy().replace('\'', "''");
        let dir_esc = exe_dir.replace('\'', "''");
        let ps = format!(
            "$desk = [Environment]::GetFolderPath('Desktop'); \
             $lnk = Join-Path $desk 'MimoScan.lnk'; \
             $sh = New-Object -ComObject WScript.Shell; \
             $sc = $sh.CreateShortcut($lnk); \
             $sc.TargetPath = '{exe_esc}'; \
             $sc.WorkingDirectory = '{dir_esc}'; \
             $sc.Description = 'MimoScan v{} Local Full-Text Search'; \
             $sc.Save(); \
             Write-Output $lnk",
            env!("CARGO_PKG_VERSION")
        );
        let out = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Kısayol oluşturulamadı: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
    #[cfg(not(windows))]
    {
        Err("Masaüstü kısayolu yalnızca Windows üzerinde desteklenir.".to_string())
    }
}

#[tauri::command]
pub fn read_pdf_page_preview(path: String, page_index: u32) -> Result<PdfPagePreview, String> {
    let p = Path::new(&path);
    if !p.exists() {
        return Err("PDF dosyası bulunamadı.".to_string());
    }
    let (data_url, page_count) = render_pdf_page_preview_base64(p, page_index)?;
    Ok(PdfPagePreview {
        data_url,
        page_index,
        page_count,
    })
}

#[tauri::command]
pub fn open_file_native(path: String) -> Result<(), String> {
    let p = Path::new(&path);
    if !p.exists() {
        return Err(format!("Dosya bulunamadı: {path}"));
    }

    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let op: Vec<u16> = OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let file: Vec<u16> = OsStr::new(&path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let res = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res.0 as isize) <= 32 {
            return Err(format!("Windows dosyayı açamadı (kod: {})", res.0 as isize));
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        let _ = path;
        Ok(())
    }
}

#[tauri::command]
pub fn reveal_in_explorer_native(path: String) -> Result<(), String> {
    let p = Path::new(&path);
    if !p.exists() {
        return Err(format!("Dosya bulunamadı: {path}"));
    }

    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(format!("/select,{path}"))
            .spawn()
            .map_err(|e| format!("Dosya Gezgini açılamadı: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
pub fn open_folder_native(path: String) -> Result<(), String> {
    let p = Path::new(&path);
    if !p.exists() {
        return Err(format!("Klasör bulunamadı: {path}"));
    }
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("Klasör açılamadı: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
pub fn read_image_preview(path: String) -> Result<String, String> {
    let p = Path::new(&path);
    if !p.exists() {
        return Err("Resim dosyası bulunamadı.".to_string());
    }
    let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
    if meta.len() > 15 * 1024 * 1024 {
        return Err("Önizleme için resim 15 MB sınırını aşıyor.".to_string());
    }
    let bytes = std::fs::read(p).map_err(|e| format!("Resim okunamadı: {e}"))?;
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        _ => "application/octet-stream",
    };
    let b64 = encode_base64(&bytes);
    Ok(format!("data:{mime};base64,{b64}"))
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}
