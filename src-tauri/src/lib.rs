pub mod commands;

use crate::commands::{AppState, GLOBAL_HOTKEY_ENABLED};
use anytext_engine::db::IndexDb;
use anytext_engine::http_api::HttpApiService;
use anytext_engine::indexer::IndexerService;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, WindowEvent};

fn preferred_data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let candidate = exe_dir.join("MimoScanIndex");
            if std::fs::create_dir_all(&candidate).is_ok() {
                let probe = candidate.join(".write_probe");
                if std::fs::write(&probe, b"ok").is_ok() {
                    let _ = std::fs::remove_file(&probe);
                    return candidate;
                }
            }
        }
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("com.mimoscan.desktop")
        .join("index")
}

fn instance_lock_path() -> PathBuf {
    preferred_data_dir().join("instance.lock")
}

fn remove_instance_lock() {
    let _ = std::fs::remove_file(instance_lock_path());
}

fn append_log(msg: &str) {
    let dir = preferred_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("app.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{ts}] {msg}");
    }
}

#[cfg(windows)]
fn bring_existing_window_to_front(target_pids: &[u32]) -> bool {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumWindows, GetWindow, GetWindowThreadProcessId,
        SetForegroundWindow, ShowWindow, ASFW_ANY, GW_OWNER, SW_RESTORE, SW_SHOW,
    };

    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }

    for lock_candidate in [
        instance_lock_path(),
        preferred_data_dir()
            .parent()
            .map(|p| p.join("AnytextIndex").join("instance.lock"))
            .unwrap_or_default(),
    ] {
        if let Ok(raw) = std::fs::read_to_string(lock_candidate) {
            if let Some((_pid_str, port_str)) = raw.trim().split_once(':') {
                if let Ok(port) = port_str.parse::<u16>() {
                    if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
                        let _ = stream.write_all(b"SHOW\n");
                        let _ = stream.flush();
                    }
                }
            }
        }
    }

    struct EnumCtx<'a> {
        pids: &'a [u32],
        found: bool,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut EnumCtx<'_>);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if ctx.pids.contains(&pid) {
            let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
            if owner.0.is_null() {
                let mut buf = [0u16; 256];
                let len = windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut buf);
                let title = String::from_utf16_lossy(&buf[..len as usize]);
                if title.contains("MimoScan") || title.contains("Anytext") {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                    ctx.found = true;
                    return BOOL(0);
                }
            }
        }
        BOOL(1)
    }

    let mut ctx = EnumCtx {
        pids: target_pids,
        found: false,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.found
}

#[cfg(windows)]
fn find_other_mimoscan_pids() -> Vec<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let my_pid = std::process::id();
    let mut pids = Vec::new();

    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let exe_name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if (exe_name.eq_ignore_ascii_case("mimoscan.exe")
                    || exe_name.eq_ignore_ascii_case("anytext.exe"))
                    && entry.th32ProcessID != my_pid
                {
                    pids.push(entry.th32ProcessID);
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    pids
}

#[cfg(windows)]
fn terminate_pids(pids: &[u32]) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE,
    };

    for &pid in pids {
        unsafe {
            if let Ok(handle) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
                let _ = TerminateProcess(handle, 0);
                let _ = WaitForSingleObject(handle, 3000);
                let _ = CloseHandle(handle);
            }
        }
    }
}

#[cfg(windows)]
fn handle_existing_instance_prompt(start_minimized: bool) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDCANCEL, IDNO, IDYES, MB_ICONWARNING, MB_YESNOCANCEL,
    };

    let other_pids = find_other_mimoscan_pids();
    if other_pids.is_empty() {
        return true;
    }
    if start_minimized {
        return false;
    }

    let title: Vec<u16> = OsStr::new("MimoScan Zaten Çalışıyor")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let body: Vec<u16> = OsStr::new(
        "MimoScan zaten çalışıyor.\n\n\
         • EVET: Eski uygulamayı kapatıp yeni pencereyi aç\n\
         • HAYIR: Mevcut pencereyi göster / öne getir\n\
         • İPTAL: Çık",
    )
    .encode_wide()
    .chain(std::iter::once(0))
    .collect();

    let choice = unsafe {
        MessageBoxW(
            None,
            PCWSTR(body.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_YESNOCANCEL | MB_ICONWARNING,
        )
    };

    if choice == IDYES {
        append_log("Kullanıcı eski MimoScan sürecini kapatıp yenisini açmayı seçti.");
        terminate_pids(&other_pids);
        remove_instance_lock();
        std::thread::sleep(std::time::Duration::from_millis(350));
        true
    } else if choice == IDNO {
        let _ = bring_existing_window_to_front(&other_pids);
        false
    } else if choice == IDCANCEL {
        false
    } else {
        false
    }
}

#[cfg(windows)]
fn show_error_dialog(title: &str, body: &str) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    let w_title: Vec<u16> = OsStr::new(title)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let w_body: Vec<u16> = OsStr::new(body)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(w_body.as_ptr()),
            PCWSTR(w_title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn migrate_legacy_db_if_needed(target_db: &PathBuf, app: &tauri::App) {
    if target_db.exists() {
        return;
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            candidates.push(exe_dir.join("AnytextIndex").join("anytext.db"));
        }
    }
    if let Ok(local_dir) = app.path().app_local_data_dir() {
        candidates.push(local_dir.join("index").join("anytext.db"));
    }
    if let Some(local_base) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        candidates.push(local_base.join("com.anytext.desktop").join("index").join("anytext.db"));
    }

    for legacy_db in candidates {
        if legacy_db.exists() && legacy_db != *target_db {
            append_log(&format!(
                "Eski indeks MimoScanIndex'e taşınıyor: {} -> {}",
                legacy_db.display(),
                target_db.display()
            ));
            let _ = IndexDb::open(legacy_db.clone());
            if let Some(parent) = target_db.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::copy(&legacy_db, target_db);
            let legacy_wal = legacy_db.with_file_name("anytext.db-wal");
            if legacy_wal.exists() {
                let target_wal = target_db.with_file_name("anytext.db-wal");
                let _ = std::fs::copy(&legacy_wal, &target_wal);
            }
            break;
        }
    }
}

fn start_instance_ipc_listener(handle: tauri::AppHandle) {
    let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
        return;
    };
    let Ok(addr) = listener.local_addr() else {
        return;
    };
    let lock_content = format!("{}:{}", std::process::id(), addr.port());
    let _ = std::fs::write(instance_lock_path(), lock_content);

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut s = stream;
            let mut buf = [0u8; 32];
            if let Ok(n) = s.read(&mut buf) {
                let msg = String::from_utf8_lossy(&buf[..n]);
                if msg.contains("SHOW") {
                    if let Some(win) = handle.get_webview_window("main") {
                        let _ = win.show();
                        let _ = win.unminimize();
                        let _ = win.set_focus();
                    }
                }
            }
        }
    });
}

#[cfg(windows)]
fn start_global_hotkey_listener(handle: tauri::AppHandle) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

    std::thread::spawn(move || unsafe {
        if RegisterHotKey(None, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 0x46).is_err() {
            append_log("Global kısayol (Ctrl+Alt+F) kaydedilemedi.");
            return;
        }
        append_log("Global kısayol aktif: Ctrl+Alt+F");
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY && GLOBAL_HOTKEY_ENABLED.load(Ordering::Relaxed) {
                if let Some(win) = handle.get_webview_window("main") {
                    let _ = win.show();
                    let _ = win.unminimize();
                    let _ = win.set_focus();
                }
                let _ = handle.emit("focus-search", ());
            }
        }
    });
}

#[cfg(windows)]
fn show_tray_minimized_notice() {
    use std::os::windows::process::CommandExt;
    use std::sync::atomic::AtomicBool;
    static BALLOON_ACTIVE: AtomicBool = AtomicBool::new(false);

    if BALLOON_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    std::thread::spawn(|| {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let ps = r#"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$n = New-Object System.Windows.Forms.NotifyIcon
$n.Icon = [System.Drawing.SystemIcons]::Information
$n.Visible = $true
$n.BalloonTipTitle = 'MimoScan Görev Çubuğu Tepsisinde'
$n.BalloonTipText = 'Buradayım! Arama yapmak için simgeye tıklayın (Ctrl+Alt+F). İsterseniz sağ tıklayıp tamamen kapatabilirsiniz.'
$n.BalloonTipIcon = [System.Windows.Forms.ToolTipIcon]::Info
$n.ShowBalloonTip(4500)
Start-Sleep -Milliseconds 5000
$n.Visible = $false
$n.Dispose()
"#;
        let _ = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        BALLOON_ACTIVE.store(false, Ordering::SeqCst);
    });
}

fn setup_system_tray(app: &tauri::App, data_dir_str: String) -> Result<(), String> {
    let show_item = MenuItem::with_id(app, "show", "Pencereyi Göster / Öne Getir", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let hide_item = MenuItem::with_id(app, "hide", "Tepsiye Gizle (Arka Plan)", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let sep1 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let sync_item = MenuItem::with_id(app, "sync", "İndeksi Eşitle (Sync)", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let folder_item =
        MenuItem::with_id(app, "open_index", "İndeks Klasörünü Aç", true, None::<&str>)
            .map_err(|e| e.to_string())?;
    let sep2 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let quit_item = MenuItem::with_id(app, "quit", "Çıkış (Tamamen Kapat)", true, None::<&str>)
        .map_err(|e| e.to_string())?;

    let menu = Menu::with_items(
        app,
        &[
            &show_item,
            &hide_item,
            &sep1,
            &sync_item,
            &folder_item,
            &sep2,
            &quit_item,
        ],
    )
    .map_err(|e| e.to_string())?;

    let mut builder = TrayIconBuilder::with_id("mimoscan-tray")
        .menu(&menu)
        .tooltip("MimoScan v0.3.0 — Yerel & Web Tam Metin Arama (Ctrl+Alt+F)")
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.show();
                    let _ = win.unminimize();
                    let _ = win.set_focus();
                }
            }
        })
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "show" => {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.show();
                    let _ = win.unminimize();
                    let _ = win.set_focus();
                }
            }
            "hide" => {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.hide();
                }
            }
            "sync" => {
                let state = app.state::<AppState>();
                state.indexer.start_background_sync(None);
            }
            "open_index" => {
                let _ = commands::open_folder_native(data_dir_str.clone());
            }
            "quit" => {
                remove_instance_lock();
                app.exit(0);
            }
            _ => {}
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    std::panic::set_hook(Box::new(|info| {
        if anytext_engine::ocr::is_panic_suppressed() {
            return;
        }
        let msg = format!("PANIC: {info}");
        append_log(&msg);
        #[cfg(windows)]
        show_error_dialog("MimoScan Hatası", &msg);
    }));

    let start_minimized = std::env::args().any(|a| a == "--minimized");
    append_log("MimoScan v0.3.0 başlatılıyor...");

    #[cfg(windows)]
    if !handle_existing_instance_prompt(start_minimized) {
        return;
    }

    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                #[cfg(windows)]
                show_tray_minimized_notice();
            } else if matches!(event, WindowEvent::Destroyed) {
                remove_instance_lock();
            }
        })
        .setup(move |app| {
            append_log("setup() başladı");
            let data_dir = preferred_data_dir();
            let data_dir_str = data_dir.to_string_lossy().to_string();
            let db_path = data_dir.join("anytext.db");
            migrate_legacy_db_if_needed(&db_path, app);
            append_log(&format!("DB açılıyor: {}", db_path.display()));

            let db = Arc::new(IndexDb::open(db_path)?);
            let indexer = Arc::new(IndexerService::new(Arc::clone(&db)));
            let http_api = Arc::new(HttpApiService::new(Arc::clone(&db), Arc::clone(&indexer)));

            let handle_prog = app.handle().clone();
            indexer.set_progress_callback(Arc::new(move |ev| {
                let _ = handle_prog.emit("index-progress", ev);
            }));

            let handle_log = app.handle().clone();
            indexer.set_log_callback(Arc::new(move |entry| {
                let _ = handle_log.emit("index-log", entry);
            }));

            let settings = db.get_settings().unwrap_or_default();
            GLOBAL_HOTKEY_ENABLED.store(settings.global_hotkey_enabled, Ordering::Relaxed);

            if settings.watch_enabled {
                if let Err(e) = indexer.restart_watcher() {
                    append_log(&format!("Watcher başlatılamadı: {e}"));
                }
            }

            if settings.http_api_enabled {
                if let Err(e) = http_api.restart(
                    true,
                    settings.http_api_port,
                    settings.http_bind_all,
                    settings.http_access_token.clone(),
                ) {
                    append_log(&format!("Web/HTTP sunucusu başlatılamadı: {e}"));
                } else {
                    let (_, local_url, lan_url) = http_api.is_running();
                    append_log(&format!("Web/HTTP sunucusu dinliyor: {local_url} {lan_url}"));
                }
            }

            indexer.start_scheduler();

            let has_roots = db
                .list_roots()
                .map(|r| r.iter().any(|item| item.enabled))
                .unwrap_or(false);

            if has_roots
                && (settings.auto_sync_on_startup
                    || (settings.ocr_enabled && db.has_pending_ocr_work()))
            {
                append_log("İndekslenmemiş / OCR bekleyen dosyalar için artımlı senkronizasyon başlatılıyor...");
                indexer.start_background_sync(None);
            }

            app.manage(AppState {
                db,
                indexer,
                http_api,
            });

            start_instance_ipc_listener(app.handle().clone());
            #[cfg(windows)]
            start_global_hotkey_listener(app.handle().clone());

            if let Err(e) = setup_system_tray(app, data_dir_str) {
                append_log(&format!("Sistem tepsisi simgesi oluşturulamadı: {e}"));
            }

            if let Some(win) = app.get_webview_window("main") {
                if start_minimized {
                    let _ = win.hide();
                    append_log("Ana pencere --minimized parametresi ile tepside başlatıldı");
                } else {
                    let _ = win.show();
                    let _ = win.unminimize();
                    let _ = win.set_focus();
                    append_log("Ana pencere gösterildi ve odaklandı");
                }
            }

            append_log("setup() tamamlandı");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::is_search_engine_started,
            commands::search,
            commands::get_result,
            commands::get_fragment,
            commands::get_fragment_all,
            commands::get_raw_text_by_fid,
            commands::get_text_window,
            commands::reindex_single_file,
            commands::sync_index,
            commands::cancel_sync,
            commands::get_index_logs,
            commands::clear_index_logs,
            commands::list_index_roots,
            commands::add_index_root,
            commands::remove_index_root,
            commands::toggle_index_root,
            commands::get_search_history,
            commands::clear_search_history,
            commands::list_saved_searches,
            commands::save_search,
            commands::delete_saved_search,
            commands::get_settings,
            commands::update_settings,
            commands::get_index_stats_report,
            commands::export_results,
            commands::export_matching_snippets,
            commands::export_hashes_csv,
            commands::copy_files_to_dir,
            commands::move_files_to_dir,
            commands::create_desktop_shortcut,
            commands::read_pdf_page_preview,
            commands::open_file_native,
            commands::reveal_in_explorer_native,
            commands::open_folder_native,
            commands::read_image_preview,
        ])
        .run(tauri::generate_context!());

    remove_instance_lock();

    if let Err(err) = result {
        let msg = format!("Tauri çalıştırma hatası: {err}");
        append_log(&msg);
        #[cfg(windows)]
        show_error_dialog("MimoScan Hatası", &msg);
    } else {
        append_log("MimoScan normal şekilde kapandı.");
    }
}
