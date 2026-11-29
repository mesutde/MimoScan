use crate::db::IndexDb;
use crate::indexer::IndexerService;
use crate::models::SearchRequest;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::File;
use std::net::UdpSocket;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tiny_http::{Header, Method, Response, Server, StatusCode};

pub struct HttpApiService {
    db: Arc<IndexDb>,
    indexer: Arc<IndexerService>,
    running: Arc<AtomicBool>,
    active_port: Arc<Mutex<Option<u16>>>,
    bind_all: Arc<Mutex<bool>>,
    stop_flag: Mutex<Option<Arc<AtomicBool>>>,
    active_server: Mutex<Option<Arc<Server>>>,
    worker_exited: Mutex<Option<Arc<AtomicBool>>>,
}

pub fn list_lan_ips() -> Vec<String> {
    let mut ips: Vec<String> = Vec::new();
    let mut push_unique = |ip: String| {
        let trimmed = ip.trim().to_string();
        if !trimmed.is_empty()
            && !trimmed.starts_with("127.")
            && !trimmed.starts_with("169.254.")
            && !ips.contains(&trimmed)
        {
            ips.push(trimmed);
        }
    };

    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(local) = sock.local_addr() {
                if !local.ip().is_loopback() {
                    push_unique(local.ip().to_string());
                }
            }
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        if let Ok(out) = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue | Where-Object { $_.IPAddress -ne '127.0.0.1' -and $_.IPAddress -notlike '169.254.*' -and $_.InterfaceAlias -notmatch 'vEthernet|WSL|Loopback|VirtualBox|VMware' } | Sort-Object InterfaceMetric | Select-Object -ExpandProperty IPAddress",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    push_unique(line.to_string());
                }
            }
        }
    }

    ips.sort_by_key(|ip| {
        if ip.starts_with("192.168.") {
            0
        } else if ip.starts_with("10.") {
            1
        } else {
            2
        }
    });
    ips
}

pub fn local_lan_ip() -> Option<String> {
    list_lan_ips().into_iter().next()
}

impl HttpApiService {
    pub fn new(db: Arc<IndexDb>, indexer: Arc<IndexerService>) -> Self {
        Self {
            db,
            indexer,
            running: Arc::new(AtomicBool::new(false)),
            active_port: Arc::new(Mutex::new(None)),
            bind_all: Arc::new(Mutex::new(false)),
            stop_flag: Mutex::new(None),
            active_server: Mutex::new(None),
            worker_exited: Mutex::new(None),
        }
    }

    pub fn is_running(&self) -> (bool, String, String) {
        let is_up = self.running.load(Ordering::Relaxed);
        let port = self
            .active_port
            .lock()
            .ok()
            .and_then(|g| *g)
            .unwrap_or(19780);
        let is_all = self.bind_all.lock().ok().map(|g| *g).unwrap_or(false);
        let local_url = format!("http://127.0.0.1:{port}");
        let lan_url = if is_up && is_all {
            local_lan_ip()
                .map(|ip| format!("http://{ip}:{port}"))
                .unwrap_or_default()
        } else {
            String::new()
        };
        (is_up, local_url, lan_url)
    }

    pub fn restart(
        &self,
        enabled: bool,
        port: u16,
        bind_all: bool,
        access_token: String,
    ) -> Result<(), String> {
        if let Ok(mut guard) = self.stop_flag.lock() {
            if let Some(old_stop) = guard.take() {
                old_stop.store(true, Ordering::SeqCst);
            }
        }
        if let Ok(mut srv_guard) = self.active_server.lock() {
            if let Some(old_srv) = srv_guard.take() {
                old_srv.unblock();
            }
        }
        if let Ok(p) = self.active_port.lock() {
            if let Some(old_port) = *p {
                let _ = std::net::TcpStream::connect(("127.0.0.1", old_port));
            }
        }
        if let Ok(mut done_guard) = self.worker_exited.lock() {
            if let Some(done_flag) = done_guard.take() {
                for _ in 0..25 {
                    if done_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
            }
        }

        self.running.store(false, Ordering::SeqCst);
        if let Ok(mut p) = self.active_port.lock() {
            *p = None;
        }

        if !enabled {
            return Ok(());
        }

        let host = if bind_all { "0.0.0.0" } else { "127.0.0.1" };
        let addr = format!("{host}:{port}");
        let mut last_err = String::new();
        let mut bound_server = None;
        for attempt in 0..4 {
            match Server::http(&addr) {
                Ok(srv) => {
                    bound_server = Some(Arc::new(srv));
                    break;
                }
                Err(e) => {
                    last_err = e.to_string();
                    if attempt < 3 {
                        std::thread::sleep(std::time::Duration::from_millis(80));
                    }
                }
            }
        }
        let server = bound_server
            .ok_or_else(|| format!("Web/HTTP sunucusu başlatılamadı ({addr}): {last_err}"))?;

        let stop = Arc::new(AtomicBool::new(false));
        let exited = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = self.stop_flag.lock() {
            *guard = Some(Arc::clone(&stop));
        }
        if let Ok(mut srv_guard) = self.active_server.lock() {
            *srv_guard = Some(Arc::clone(&server));
        }
        if let Ok(mut done_guard) = self.worker_exited.lock() {
            *done_guard = Some(Arc::clone(&exited));
        }
        if let Ok(mut p) = self.active_port.lock() {
            *p = Some(port);
        }
        if let Ok(mut b) = self.bind_all.lock() {
            *b = bind_all;
        }
        self.running.store(true, Ordering::SeqCst);

        let db = Arc::clone(&self.db);
        let indexer = Arc::clone(&self.indexer);
        let running = Arc::clone(&self.running);
        let token_req = access_token.trim().to_string();

        std::thread::spawn(move || {
            for req in server.incoming_requests() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let db_c = Arc::clone(&db);
                let idx_c = Arc::clone(&indexer);
                let tok_c = token_req.clone();
                std::thread::spawn(move || {
                    handle_http_request(req, &db_c, &idx_c, &tok_c);
                });
            }
            running.store(false, Ordering::SeqCst);
            exited.store(true, Ordering::SeqCst);
        });

        Ok(())
    }
}

fn handle_http_request(
    mut req: tiny_http::Request,
    db: &Arc<IndexDb>,
    indexer: &Arc<IndexerService>,
    token_req: &str,
) {
    let raw_url = req.url().to_string();
    let (path, query_str) = raw_url.split_once('?').unwrap_or((&raw_url, ""));
    let params = parse_query_params(query_str);
    let method = req.method().clone();

    if method == Method::Get && path == "/favicon.ico" {
        let _ = req.respond(Response::empty(StatusCode(204)));
        return;
    }

    if method == Method::Get && (path == "/" || path == "/index.html") {
        let _ = req.respond(html_response(200, WEB_UI_HTML));
        return;
    }

    if method == Method::Get && path == "/health" {
        let body = json!({
            "ok": true,
            "app": "MimoScan",
            "version": "0.6.0",
            "authRequired": !token_req.is_empty(),
        })
        .to_string();
        let _ = req.respond(json_response(200, body));
        return;
    }

    // Token check for API / download / RPC / MCP endpoints when configured
    if !token_req.is_empty() {
        let header_tok = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("X-MimoScan-Token"))
            .map(|h| h.value.as_str().trim().to_string());
        let query_tok = params.get("token").cloned();
        let ok = header_tok.as_deref() == Some(token_req)
            || query_tok.as_deref() == Some(token_req);
        if !ok {
            let _ = req.respond(json_response(
                401,
                json!({ "error": "Erişim reddedildi: geçerli PIN/Token gerekli." }).to_string(),
            ));
            return;
        }
    }

    if method == Method::Get && path == "/api/search" {
        let q = params.get("q").cloned().unwrap_or_default();
        let cat = params.get("cat").cloned().filter(|s| !s.is_empty());
        let use_regex = params.get("regex").map(|v| v == "1" || v == "true").unwrap_or(false);
        let name_only = params.get("nameOnly").map(|v| v == "1" || v == "true").unwrap_or(false);
        let limit = params
            .get("limit")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(60)
            .clamp(1, 200);
        let offset = params
            .get("offset")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);

        let search_req = SearchRequest {
            query: q,
            limit,
            offset,
            file_category: cat,
            use_regex,
            name_only,
            ..Default::default()
        };
        match db.search(&search_req) {
            Ok(res) => {
                let body = serde_json::to_string(&res).unwrap_or_else(|_| "{}".into());
                let _ = req.respond(json_response(200, body));
            }
            Err(e) => {
                let _ = req.respond(json_response(500, json!({ "error": e }).to_string()));
            }
        }
        return;
    }

    if method == Method::Get && path == "/api/preview" {
        let fid = params.get("fid").cloned().unwrap_or_default();
        match db.get_raw_text_by_fid(&fid) {
            Ok(res) => {
                let body = serde_json::to_string(&res).unwrap_or_else(|_| "{}".into());
                let _ = req.respond(json_response(200, body));
            }
            Err(e) => {
                let _ = req.respond(json_response(404, json!({ "error": e }).to_string()));
            }
        }
        return;
    }

    if method == Method::Get && path == "/download" {
        let fid = params.get("fid").cloned().unwrap_or_default();
        match db.get_file_path_by_fid(&fid) {
            Ok(file_path) => {
                let p = Path::new(&file_path);
                if let Ok(file) = File::open(p) {
                    let fname = p
                        .file_name()
                        .map(|n| n.to_string_lossy().replace('"', "_"))
                        .unwrap_or_else(|| "download.bin".to_string());
                    let ct = Header::from_bytes(
                        &b"Content-Type"[..],
                        &b"application/octet-stream"[..],
                    )
                    .unwrap();
                    let cd = Header::from_bytes(
                        &b"Content-Disposition"[..],
                        format!("attachment; filename=\"{fname}\"").as_bytes(),
                    )
                    .unwrap();
                    let resp = Response::from_file(file).with_header(ct).with_header(cd);
                    let _ = req.respond(resp);
                } else {
                    let _ = req.respond(json_response(
                        404,
                        json!({ "error": "Dosya diskte bulunamadı." }).to_string(),
                    ));
                }
            }
            Err(e) => {
                let _ = req.respond(json_response(404, json!({ "error": e }).to_string()));
            }
        }
        return;
    }

    if method == Method::Post && (path == "/rpc" || path == "/mcp") {
        let mut raw = String::new();
        let _ = req.as_reader().read_to_string(&mut raw);
        let resp_body = if path == "/mcp" {
            handle_mcp(db, indexer, &raw)
        } else {
            handle_rpc(db, indexer, &raw)
        };
        let _ = req.respond(json_response(200, resp_body));
        return;
    }

    let _ = req.respond(json_response(
        404,
        json!({
            "error": "Not found",
            "endpoints": ["/", "/api/search", "/api/preview", "/download", "/health", "/rpc", "/mcp"]
        })
        .to_string(),
    ));
}

fn parse_query_params(qs: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in qs.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

fn percent_decode(input: &str) -> String {
    let mut bytes = Vec::with_capacity(input.len());
    let raw = input.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'+' {
            bytes.push(b' ');
            i += 1;
        } else if raw[i] == b'%' && i + 2 < raw.len() {
            if let Ok(hex_str) = std::str::from_utf8(&raw[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex_str, 16) {
                    bytes.push(b);
                    i += 3;
                    continue;
                }
            }
            bytes.push(raw[i]);
            i += 1;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn html_response(status: u16, body: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    let ct = Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap();
    let cc = Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap();
    let cn = Header::from_bytes(&b"Connection"[..], &b"close"[..]).unwrap();
    Response::from_string(body)
        .with_status_code(StatusCode(status))
        .with_header(ct)
        .with_header(cc)
        .with_header(cn)
}

fn json_response(status: u16, body: String) -> Response<std::io::Cursor<Vec<u8>>> {
    let ct =
        Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap();
    let cc = Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap();
    let cn = Header::from_bytes(&b"Connection"[..], &b"close"[..]).unwrap();
    Response::from_string(body)
        .with_status_code(StatusCode(status))
        .with_header(ct)
        .with_header(cc)
        .with_header(cn)
}

fn handle_rpc(db: &Arc<IndexDb>, indexer: &Arc<IndexerService>, raw: &str) -> String {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } }).to_string();
    };
    let id = val.get("id").cloned().unwrap_or(Value::Null);
    let method = val.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = val.get("params").cloned().unwrap_or_else(|| json!({}));

    match dispatch_method(db, indexer, method, &params) {
        Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "errno": 0, "result": res }).to_string(),
        Err(msg) => json!({ "jsonrpc": "2.0", "id": id, "errno": -1, "error": { "code": -32000, "message": msg } }).to_string(),
    }
}

fn handle_mcp(db: &Arc<IndexDb>, indexer: &Arc<IndexerService>, raw: &str) -> String {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } }).to_string();
    };
    let id = val.get("id").cloned().unwrap_or(Value::Null);
    let method = val.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = val.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "serverInfo": { "name": "mimoscan-mcp", "version": "0.6.0" },
                "capabilities": { "tools": {} }
            }
        })
        .to_string(),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
                    { "name": "anytxt.v1.status", "description": "Get search engine status and indexed file count", "inputSchema": { "type": "object", "properties": {} } },
                    { "name": "anytxt.v1.search", "description": "Full-text search across indexed documents", "inputSchema": { "type": "object", "properties": { "query": { "type": "string" }, "limit": { "type": "integer" }, "offset": { "type": "integer" }, "filterDir": { "type": "string" }, "useRegex": { "type": "boolean" } }, "required": ["query"] } },
                    { "name": "anytxt.v1.getFragmentAll", "description": "Get all matching fragments for a fid", "inputSchema": { "type": "object", "properties": { "fid": { "type": "string" }, "query": { "type": "string" } }, "required": ["fid", "query"] } },
                    { "name": "anytxt.v1.getText", "description": "Get raw indexed text by fid", "inputSchema": { "type": "object", "properties": { "fid": { "type": "string" } }, "required": ["fid"] } },
                    { "name": "anytxt_list_index_roots", "description": "List configured index root directories", "inputSchema": { "type": "object", "properties": {} } },
                    { "name": "anytxt.v1.syncIndex", "description": "Trigger incremental background index sync", "inputSchema": { "type": "object", "properties": {} } }
                ]
            }
        })
        .to_string(),
        "tools/call" => {
            let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match dispatch_method(db, indexer, name, &args) {
                Ok(res) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "content": [{ "type": "text", "text": serde_json::to_string_pretty(&res).unwrap_or_default() }] }
                })
                .to_string(),
                Err(msg) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "isError": true, "content": [{ "type": "text", "text": msg }] }
                })
                .to_string(),
            }
        }
        _ => handle_rpc(db, indexer, raw),
    }
}

fn dispatch_method(
    db: &Arc<IndexDb>,
    indexer: &Arc<IndexerService>,
    method: &str,
    params: &Value,
) -> Result<Value, String> {
    match method {
        "anytxt.v1.status" | "ATRpcServer.Searcher.V1.IsSearchEngineStarted" => {
            let (indexed_files, total_bytes, root_count) = db.get_stats()?;
            Ok(json!({
                "started": true,
                "app": "MimoScan",
                "version": "0.6.0",
                "indexedFiles": indexed_files,
                "totalBytes": total_bytes,
                "rootCount": root_count,
                "watcherActive": indexer.is_watcher_active(),
                "progress": indexer.progress_snapshot(),
            }))
        }
        "anytxt_list_index_roots" => {
            let roots = db.list_roots()?;
            Ok(serde_json::to_value(roots).map_err(|e| e.to_string())?)
        }
        "anytxt.v1.search"
        | "anytxt.v1.getResult"
        | "ATRpcServer.Searcher.V1.Search"
        | "ATRpcServer.Searcher.V1.GetResult" => {
            let req = SearchRequest {
                query: params
                    .get("query")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                limit: params
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(50)
                    .clamp(1, 100) as usize,
                offset: params.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                filter_dir: params
                    .get("filterDir")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                file_category: params
                    .get("fileCategory")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                extension: params
                    .get("extension")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                use_regex: params
                    .get("useRegex")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                ..Default::default()
            };
            let res = db.search(&req)?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "anytxt.v1.getFragment" | "ATRpcServer.Searcher.V1.GetFragment" => {
            let fid = params.get("fid").and_then(|v| v.as_str()).unwrap_or("");
            let query = params.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let res = db.get_fragments(fid, query, 5, false)?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "anytxt.v1.getFragmentAll" | "ATRpcServer.Searcher.V1.GetFragmentAll" => {
            let fid = params.get("fid").and_then(|v| v.as_str()).unwrap_or("");
            let query = params.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let res = db.get_fragments(fid, query, 500, false)?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "anytxt.v1.getText" | "ATRpcServer.Searcher.V1.GetRawTextByFID" => {
            let fid = params.get("fid").and_then(|v| v.as_str()).unwrap_or("");
            let res = db.get_raw_text_by_fid(fid)?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "anytxt.v1.syncIndex" | "ATRpcServer.Searcher.V1.SyncIndex" => {
            let started = indexer.start_background_sync(None);
            Ok(json!({ "started": started }))
        }
        _ => Err(format!("Bilinmeyen yöntem: {method}")),
    }
}

const WEB_UI_HTML: &str = r#"<!doctype html>
<html lang="tr">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>MimoScan Web v0.6.0 — Uzaktan Arama & İndirme</title>
<style>
  :root { --bg: #0f172a; --card: #1e293b; --border: #334155; --text: #f8fafc; --muted: #94a3b8; --accent: #3b82f6; }
  body { margin: 0; font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif; background: var(--bg); color: var(--text); }
  .wrap { max-width: 980px; margin: 0 auto; padding: 20px 16px; }
  header { display: flex; justify-content: space-between; align-items: center; gap: 12px; flex-wrap: wrap; margin-bottom: 16px; }
  h1 { font-size: 20px; margin: 0; }
  .sub { font-size: 12px; color: var(--muted); }
  .bar { display: flex; gap: 8px; flex-wrap: wrap; margin-bottom: 14px; }
  input, select, button { font: inherit; border-radius: 8px; border: 1px solid var(--border); background: var(--card); color: var(--text); padding: 9px 12px; }
  input[type=text], input[type=password] { flex: 1; min-width: 220px; }
  button.primary { background: var(--accent); border-color: var(--accent); font-weight: 600; cursor: pointer; }
  button { cursor: pointer; }
  .meta { font-size: 13px; color: var(--muted); margin-bottom: 12px; }
  .card { background: var(--card); border: 1px solid var(--border); border-radius: 10px; padding: 12px 14px; margin-bottom: 10px; }
  .card-top { display: flex; justify-content: space-between; align-items: center; gap: 10px; flex-wrap: wrap; }
  .name { font-weight: 600; font-size: 14px; color: #93c5fd; word-break: break-word; }
  .info { font-size: 12px; color: var(--muted); margin-top: 3px; word-break: break-all; }
  .snip { font-size: 13px; margin-top: 8px; background: #0f172a; padding: 8px 10px; border-radius: 6px; white-space: pre-wrap; word-break: break-word; }
  .actions { display: flex; gap: 8px; }
  .dl { text-decoration: none; background: #10b981; color: #052e16; font-weight: 600; padding: 6px 10px; border-radius: 6px; font-size: 12px; }
  .pv { background: #334155; color: #fff; padding: 6px 10px; border-radius: 6px; border: none; font-size: 12px; }
  dialog { background: var(--card); color: var(--text); border: 1px solid var(--border); border-radius: 12px; max-width: 820px; width: 92vw; max-height: 82vh; }
  dialog::backdrop { background: rgba(0,0,0,0.7); }
  pre { white-space: pre-wrap; word-break: break-word; background: #0f172a; padding: 12px; border-radius: 8px; max-height: 60vh; overflow: auto; font-size: 12px; }
</style>
</head>
<body>
<div class="wrap">
  <header>
    <div>
      <h1>MimoScan Web <span style="font-size:12px;color:#93c5fd">v0.6.0</span></h1>
      <div class="sub">Yerel &amp; Uzak Arşiv Arama ve İndirme Arayüzü</div>
    </div>
    <input id="tok" type="password" placeholder="PIN / Token (gerekiyorsa)" style="max-width:210px;flex:0 0 auto" />
  </header>
  <form id="f" class="bar">
    <input id="q" type="text" placeholder="Aranacak kelime, T.C., dosya adı veya ,, ile çoklu arama..." autofocus />
    <select id="cat">
      <option value="all">Tümü</option>
      <option value="office_pdf">Office / PDF / UDF</option>
      <option value="text">Metin (TXT / MD)</option>
      <option value="data">Veri (CSV / JSON)</option>
      <option value="archive">Arşiv (ZIP / 7Z / RAR)</option>
      <option value="image">Resim (OCR)</option>
    </select>
    <label style="display:flex;align-items:center;gap:5px;font-size:13px"><input id="rx" type="checkbox" style="min-width:auto" /> Regex</label>
    <button type="submit" class="primary">Ara</button>
  </form>
  <div id="meta" class="meta">Arama yapmak için terim girin...</div>
  <div id="list"></div>
</div>
<dialog id="dlg">
  <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:8px">
    <strong id="dlgTitle">Önizleme</strong>
    <button onclick="document.getElementById('dlg').close()">Kapat</button>
  </div>
  <pre id="dlgBody"></pre>
</dialog>
<script>
const $ = (id) => document.getElementById(id);
const tok = () => $('tok').value.trim();
function fmtBytes(b){ if(b<1024)return b+' B'; if(b<1048576)return (b/1024).toFixed(1)+' KB'; return (b/1048576).toFixed(2)+' MB'; }
function fmtDate(ms){ return ms ? new Date(ms).toLocaleString() : '-'; }
async function doSearch(){
  const q = $('q').value.trim();
  if(!q){ $('list').innerHTML=''; $('meta').textContent='Arama yapmak için terim girin...'; return; }
  $('meta').textContent = 'Aranıyor...';
  const p = new URLSearchParams({ q, cat: $('cat').value, regex: $('rx').checked ? '1':'0', limit: '60' });
  if(tok()) p.set('token', tok());
  const r = await fetch('/api/search?' + p.toString());
  const d = await r.json();
  if(d.error){ $('meta').textContent = d.error; $('list').innerHTML=''; return; }
  if(d.queryError){ $('meta').textContent = d.queryError; $('list').innerHTML=''; return; }
  $('meta').textContent = d.totalHits + ' sonuç bulundu (' + d.elapsedMs + ' ms)';
  $('list').innerHTML = d.records.map(rec => {
    const dp = new URLSearchParams({ fid: rec.fid }); if(tok()) dp.set('token', tok());
    return `<div class="card">
      <div class="card-top">
        <span class="name">${escapeHtml(rec.name)} <small style="color:#94a3b8">(.${escapeHtml(rec.ext)})</small></span>
        <div class="actions">
          <button class="pv" onclick="previewFile('${rec.fid}', '${escapeJs(rec.name)}')">Önizle</button>
          <a class="dl" href="/download?${dp.toString()}">İndir</a>
        </div>
      </div>
      <div class="info">${escapeHtml(rec.file)} • ${fmtBytes(rec.size)} • Son Güncelleme: ${fmtDate(rec.lastModify)}</div>
      ${rec.snipset ? `<div class="snip">${escapeHtml(rec.snipset)}</div>` : ''}
    </div>`;
  }).join('');
}
async function previewFile(fid, name){
  const p = new URLSearchParams({ fid }); if(tok()) p.set('token', tok());
  $('dlgTitle').textContent = name; $('dlgBody').textContent = 'Yükleniyor...'; $('dlg').showModal();
  const r = await fetch('/api/preview?' + p.toString());
  const d = await r.json();
  $('dlgBody').textContent = d.error || d.text || '(Boş)';
}
function escapeHtml(s){ return String(s||'').replace(/[&<>"]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c])); }
function escapeJs(s){ return String(s||'').replace(/['\\]/g, '\\$&'); }
$('f').addEventListener('submit', e => { e.preventDefault(); doSearch(); });
</script>
</body>
</html>"#;
