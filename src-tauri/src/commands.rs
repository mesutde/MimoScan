use anytext_engine::db::IndexDb;
use anytext_engine::http_api::HttpApiService;
use anytext_engine::indexer::{format_export_report, IndexerService};
use anytext_engine::models::{
    AppSettings, EngineStatus, GetFragmentResponse, IndexLogEntry, IndexRoot, IndexStatsReport,
    RawTextResponse, SavedSearch, SearchHistoryItem, SearchRequest, SearchResponse,
    SearchResultRecord, TextWindowResponse,
};
use anytext_engine::ocr::{detect_ocr_engines, render_pdf_page_preview_base64};
use md5::Md5;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::State;

pub static GLOBAL_HOTKEY_ENABLED: AtomicBool = AtomicBool::new(true);

pub struct AppState {
    pub db: Arc<IndexDb>,
    pub indexer: Arc<IndexerService>,
    pub http_api: Arc<HttpApiService>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfPagePreview {
    pub data_url: String,
    pub page_index: u32,
    pub page_count: u32,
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
                .args(["add", run_key, "/v", "MimoScan", "/t", "REG_SZ", "/d", &val, "/f"])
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
    let (indexed_files, total_bytes, root_count) = state.db.get_stats()?;
    let settings = state.db.get_settings().unwrap_or_default();
    let db_path = state.db.db_path().to_string_lossy().to_string();
    let db_dir = state
        .db
        .db_path()
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let (http_api_running, http_api_url, http_lan_url) = state.http_api.is_running();

    Ok(EngineStatus {
        started: true,
        version: env!("CARGO_PKG_VERSION").to_string(),
        db_path,
        db_dir,
        indexed_files,
        total_bytes,
        db_file_bytes: state.db.get_db_file_size(),
        root_count,
        watcher_active: state.indexer.is_watcher_active(),
        ocr_enabled: settings.ocr_enabled,
        ocr_engine: settings.ocr_engine,
        http_api_running,
        http_api_url,
        http_lan_url,
        available_ocr_engines: detect_ocr_engines(),
        progress: state.indexer.progress_snapshot(),
    })
}

#[tauri::command]
pub fn search(state: State<'_, AppState>, request: SearchRequest) -> Result<SearchResponse, String> {
    state.db.search(&request)
}

#[tauri::command]
pub fn get_result(
    state: State<'_, AppState>,
    request: SearchRequest,
) -> Result<SearchResponse, String> {
    state.db.search(&request)
}

#[tauri::command]
pub fn get_fragment(
    state: State<'_, AppState>,
    fid: String,
    query: String,
    limit: Option<usize>,
    use_regex: Option<bool>,
) -> Result<GetFragmentResponse, String> {
    state
        .db
        .get_fragments(&fid, &query, limit.unwrap_or(5), use_regex.unwrap_or(false))
}

#[tauri::command]
pub fn get_fragment_all(
    state: State<'_, AppState>,
    fid: String,
    query: String,
    limit: Option<usize>,
    use_regex: Option<bool>,
) -> Result<GetFragmentResponse, String> {
    state
        .db
        .get_fragments(&fid, &query, limit.unwrap_or(150), use_regex.unwrap_or(false))
}

#[tauri::command]
pub fn get_raw_text_by_fid(
    state: State<'_, AppState>,
    fid: String,
) -> Result<RawTextResponse, String> {
    state.db.get_raw_text_by_fid(&fid)
}

#[tauri::command]
pub fn get_text_window(
    state: State<'_, AppState>,
    fid: String,
    start_line: usize,
    line_count: usize,
) -> Result<TextWindowResponse, String> {
    state.db.get_text_window(&fid, start_line, line_count)
}

#[tauri::command]
pub fn reindex_single_file(state: State<'_, AppState>, fid: String) -> Result<bool, String> {
    state.indexer.reindex_single_file(&fid)
}

#[tauri::command]
pub fn sync_index(
    state: State<'_, AppState>,
    target_root: Option<String>,
) -> Result<bool, String> {
    Ok(state.indexer.start_background_sync(target_root))
}

#[tauri::command]
pub fn cancel_sync(state: State<'_, AppState>) -> Result<(), String> {
    state.indexer.cancel_sync();
    Ok(())
}

#[tauri::command]
pub fn get_index_logs(state: State<'_, AppState>) -> Result<Vec<IndexLogEntry>, String> {
    Ok(state.indexer.get_logs())
}

#[tauri::command]
pub fn clear_index_logs(state: State<'_, AppState>) -> Result<(), String> {
    state.indexer.clear_logs();
    Ok(())
}

#[tauri::command]
pub fn list_index_roots(state: State<'_, AppState>) -> Result<Vec<IndexRoot>, String> {
    state.db.list_roots()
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
    let root = state.db.add_root(trimmed)?;
    let _ = state.indexer.restart_watcher();
    if sync_now.unwrap_or(true) {
        state.indexer.start_background_sync(Some(root.path.clone()));
    }
    Ok(root)
}

#[tauri::command]
pub fn remove_index_root(state: State<'_, AppState>, id: i64) -> Result<usize, String> {
    let removed = state.db.remove_root(id)?;
    let _ = state.indexer.restart_watcher();
    Ok(removed)
}

#[tauri::command]
pub fn toggle_index_root(
    state: State<'_, AppState>,
    id: i64,
    enabled: bool,
) -> Result<(), String> {
    state.db.toggle_root(id, enabled)?;
    let _ = state.indexer.restart_watcher();
    Ok(())
}

#[tauri::command]
pub fn get_search_history(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<SearchHistoryItem>, String> {
    state.db.get_search_history(limit.unwrap_or(20))
}

#[tauri::command]
pub fn clear_search_history(state: State<'_, AppState>) -> Result<(), String> {
    state.db.clear_search_history()
}

#[tauri::command]
pub fn list_saved_searches(state: State<'_, AppState>) -> Result<Vec<SavedSearch>, String> {
    state.db.list_saved_searches()
}

#[tauri::command]
pub fn save_search(state: State<'_, AppState>, item: SavedSearch) -> Result<SavedSearch, String> {
    state.db.save_search(&item)
}

#[tauri::command]
pub fn delete_saved_search(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    state.db.delete_saved_search(id)
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state.db.get_settings()
}

#[tauri::command]
pub fn update_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<(), String> {
    state.db.update_settings(&settings)?;
    GLOBAL_HOTKEY_ENABLED.store(settings.global_hotkey_enabled, Ordering::Relaxed);
    let _ = state.indexer.restart_watcher();
    state.http_api.restart(
        settings.http_api_enabled,
        settings.http_api_port,
        settings.http_bind_all,
        settings.http_access_token.clone(),
    )?;
    apply_windows_startup(settings.launch_on_windows_startup)?;
    Ok(())
}

#[tauri::command]
pub fn get_index_stats_report(
    state: State<'_, AppState>,
    status_filter: Option<String>,
    search_filter: Option<String>,
    limit: Option<usize>,
) -> Result<IndexStatsReport, String> {
    state.db.get_index_stats_report(
        status_filter.as_deref(),
        search_filter.as_deref(),
        limit.unwrap_or(600),
    )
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
    let report =
        state
            .db
            .export_matching_snippets_text(&fids, &query, use_regex.unwrap_or(false))?;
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
            let _ = state.db.delete_by_path(&raw);
            moved += 1;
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
             $sc.Description = 'MimoScan v0.2.0 Local Full-Text Search'; \
             $sc.Save(); \
             Write-Output $lnk"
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
