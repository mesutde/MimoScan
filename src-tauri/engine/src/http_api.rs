use crate::db::IndexDb;
use crate::indexer::IndexerService;
use crate::models::SearchRequest;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::net::{IpAddr, UdpSocket};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tiny_http::{Header, Method, Response, Server, StatusCode};

const MAX_CONCURRENT_REQUESTS: usize = 32;
const MAX_RPC_BODY_BYTES: usize = 1024 * 1024;
const MAX_QUERY_CHARS: usize = 4000;
const RATE_CAPACITY: f64 = 60.0;
const RATE_REFILL_PER_SEC: f64 = 30.0;

const MCP_SUPPORTED_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const MCP_LATEST_VERSION: &str = "2025-06-18";
const MCP_SESSION_TTL_MS: u64 = 60 * 60 * 1000;
const MCP_MAX_SESSIONS: usize = 64;

#[derive(Default)]
struct McpSessionStore {
    sessions: HashMap<String, McpSession>,
    next_id: u64,
}

struct McpSession {
    protocol_version: String,
    last_seen_ms: u64,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl McpSessionStore {
    fn cleanup(&mut self, now: u64) {
        self.sessions
            .retain(|_, s| now.saturating_sub(s.last_seen_ms) <= MCP_SESSION_TTL_MS);
    }

    fn create(&mut self, protocol_version: &str) -> String {
        let now = now_ms();
        self.cleanup(now);
        if self.sessions.len() >= MCP_MAX_SESSIONS {
            if let Some(oldest) = self
                .sessions
                .iter()
                .min_by_key(|(_, s)| s.last_seen_ms)
                .map(|(k, _)| k.clone())
            {
                self.sessions.remove(&oldest);
            }
        }
        self.next_id = self.next_id.wrapping_add(1);
        let id = format!("ms-{:x}-{:x}-{:x}", now, std::process::id(), self.next_id);
        self.sessions.insert(
            id.clone(),
            McpSession {
                protocol_version: protocol_version.to_string(),
                last_seen_ms: now,
            },
        );
        id
    }

    fn touch(&mut self, id: &str) -> Option<String> {
        let now = now_ms();
        self.cleanup(now);
        let session = self.sessions.get_mut(id)?;
        session.last_seen_ms = now;
        Some(session.protocol_version.clone())
    }

    fn remove(&mut self, id: &str) -> bool {
        self.sessions.remove(id).is_some()
    }
}

fn negotiate_mcp_protocol(client_version: Option<&str>) -> String {
    match client_version {
        Some(v) if MCP_SUPPORTED_VERSIONS.contains(&v) => v.to_string(),
        _ => MCP_LATEST_VERSION.to_string(),
    }
}

fn header_value(req: &tiny_http::Request, name: &str) -> Option<String> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str().trim().to_string())
        .filter(|v| !v.is_empty())
}

fn json_with_headers(
    status: u16,
    body: String,
    headers: Vec<(String, String)>,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let mut resp = json_response(status, body);
    for (k, v) in headers {
        if let Ok(h) = Header::from_bytes(k.as_bytes(), v.as_bytes()) {
            resp = resp.with_header(h);
        }
    }
    resp
}

struct RateLimiter {
    buckets: Mutex<HashMap<IpAddr, (Instant, f64)>>,
}

impl RateLimiter {
    fn new() -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
        }
    }

    fn allow(&self, ip: IpAddr) -> bool {
        let now = Instant::now();
        let Ok(mut map) = self.buckets.lock() else {
            return true;
        };
        if map.len() > 512 {
            map.retain(|_, (t, _)| now.saturating_duration_since(*t).as_secs() < 120);
        }
        let entry = map.entry(ip).or_insert((now, RATE_CAPACITY));
        let elapsed = now.saturating_duration_since(entry.0).as_secs_f64();
        entry.0 = now;
        entry.1 = (entry.1 + elapsed * RATE_REFILL_PER_SEC).min(RATE_CAPACITY);
        if entry.1 < 1.0 {
            false
        } else {
            entry.1 -= 1.0;
            true
        }
    }
}

fn token_from_header(name: &str, value: &str) -> Option<String> {
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    if name.eq_ignore_ascii_case("X-MimoScan-Token") {
        return Some(v.to_string());
    }
    if name.eq_ignore_ascii_case("Authorization") {
        for prefix in ["Bearer ", "bearer "] {
            if let Some(rest) = v.strip_prefix(prefix) {
                let token = rest.trim();
                if !token.is_empty() {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

fn extract_request_token(req: &tiny_http::Request) -> Option<String> {
    for h in req.headers() {
        if let Some(tok) = token_from_header(h.field.as_str().as_str(), h.value.as_str()) {
            return Some(tok);
        }
    }
    None
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

fn token_matches(presented: Option<&str>, expected: &str) -> bool {
    if expected.is_empty() {
        return true;
    }
    match presented {
        Some(token) => constant_time_eq(token, expected),
        None => false,
    }
}

fn authorize(req: &tiny_http::Request, expected: &str) -> bool {
    let presented = extract_request_token(req);
    token_matches(presented.as_deref(), expected)
}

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

pub fn validate_http_config(
    enabled: bool,
    bind_all: bool,
    access_token: &str,
) -> Result<(), String> {
    if !enabled {
        return Ok(());
    }
    let trimmed = access_token.trim();
    if bind_all && trimmed.len() < 8 {
        return Err(
            "Yerel ağa (0.0.0.0) açmak için en az 8 karakterlik bir PIN/Token belirlemelisiniz."
                .to_string(),
        );
    }
    if !trimmed.is_empty() && trimmed.len() < 4 {
        return Err("PIN/Token en az 4 karakter olmalıdır.".to_string());
    }
    Ok(())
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

        validate_http_config(true, bind_all, &access_token)?;
        let trimmed_token = access_token.trim().to_string();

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
        let token_req = trimmed_token;

        std::thread::spawn(move || {
            let limiter = RateLimiter::new();
            let active_requests = Arc::new(AtomicUsize::new(0));
            let mcp_sessions = Arc::new(Mutex::new(McpSessionStore::default()));
            for req in server.incoming_requests() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let remote_ip = req
                    .remote_addr()
                    .map(|addr| addr.ip())
                    .unwrap_or(IpAddr::from([127, 0, 0, 1]));
                if !limiter.allow(remote_ip) {
                    let _ = req.respond(json_response(
                        429,
                        json!({ "error": "Çok fazla istek. Lütfen kısa süre sonra tekrar deneyin." })
                            .to_string(),
                    ));
                    continue;
                }
                if active_requests.load(Ordering::SeqCst) >= MAX_CONCURRENT_REQUESTS {
                    let _ = req.respond(json_response(
                        503,
                        json!({ "error": "Sunucu meşgul. Lütfen tekrar deneyin." }).to_string(),
                    ));
                    continue;
                }
                active_requests.fetch_add(1, Ordering::SeqCst);
                let db_c = Arc::clone(&db);
                let idx_c = Arc::clone(&indexer);
                let tok_c = token_req.clone();
                let active_c = Arc::clone(&active_requests);
                let sessions_c = Arc::clone(&mcp_sessions);
                std::thread::spawn(move || {
                    handle_http_request(req, &db_c, &idx_c, &tok_c, &sessions_c);
                    active_c.fetch_sub(1, Ordering::SeqCst);
                });
            }
            running.store(false, Ordering::SeqCst);
            exited.store(true, Ordering::SeqCst);
        });

        Ok(())
    }

    /// Sunucuyu durdurur ve çalışan istek iş parçacığının bitmesini bekler.
    /// Index değiştirme/silme sırasında eski veritabanı tutamaçlarının serbest kalması için kullanılır.
    pub fn shutdown(&self) {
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
                for _ in 0..200 {
                    if done_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }
        self.running.store(false, Ordering::SeqCst);
        if let Ok(mut p) = self.active_port.lock() {
            *p = None;
        }
    }
}

fn handle_http_request(
    mut req: tiny_http::Request,
    db: &Arc<IndexDb>,
    indexer: &Arc<IndexerService>,
    token_req: &str,
    mcp_sessions: &Arc<Mutex<McpSessionStore>>,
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
        let page = WEB_UI_HTML.replace("__MIMOSCAN_VERSION__", env!("CARGO_PKG_VERSION"));
        let _ = req.respond(html_response(200, &page));
        return;
    }

    if method == Method::Get && path == "/health" {
        let body = json!({
            "ok": true,
            "app": "MimoScan",
            "version": env!("CARGO_PKG_VERSION"),
            "authRequired": !token_req.is_empty(),
        })
        .to_string();
        let _ = req.respond(json_response(200, body));
        return;
    }

    // Token yalnızca HTTP başlığından kabul edilir (X-MimoScan-Token veya Authorization: Bearer).
    // URL sorgu parametresindeki token kabul edilmez; böylece token tarayıcı geçmişine/loglara sızmaz.
    if !token_req.is_empty() && !authorize(&req, token_req) {
        let _ = req.respond(json_response(
            401,
            json!({ "error": "Erişim reddedildi: geçerli PIN/Token gerekli." }).to_string(),
        ));
        return;
    }

    if method == Method::Get && path == "/api/search" {
        let q = params.get("q").cloned().unwrap_or_default();
        if q.chars().count() > MAX_QUERY_CHARS {
            let _ = req.respond(json_response(
                400,
                json!({ "error": format!("Arama sorgusu çok uzun (en fazla {MAX_QUERY_CHARS} karakter).") })
                    .to_string(),
            ));
            return;
        }
        let cat = params.get("cat").cloned().filter(|s| !s.is_empty());
        let use_regex = params
            .get("regex")
            .map(|v| v == "1" || v == "true")
            .unwrap_or(false);
        let name_only = params
            .get("nameOnly")
            .map(|v| v == "1" || v == "true")
            .unwrap_or(false);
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
                        .map(|n| {
                            n.to_string_lossy()
                                .chars()
                                .map(|c| {
                                    if matches!(c, '"' | '\r' | '\n') {
                                        '_'
                                    } else {
                                        c
                                    }
                                })
                                .collect::<String>()
                        })
                        .unwrap_or_else(|| "download.bin".to_string());
                    let ct =
                        Header::from_bytes(&b"Content-Type"[..], &b"application/octet-stream"[..])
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

    if method == Method::Get && path == "/mcp" {
        let _ = req.respond(json_with_headers(
            405,
            json!({
                "error": "Bu sunucu SSE akışı sunmuyor; Streamable HTTP için POST /mcp kullanın.",
                "allowed": ["POST", "DELETE"]
            })
            .to_string(),
            vec![("Allow".to_string(), "POST, DELETE".to_string())],
        ));
        return;
    }

    if method == Method::Delete && path == "/mcp" {
        let Some(session_id) = header_value(&req, "Mcp-Session-Id") else {
            let _ = req.respond(json_response(
                400,
                json!({ "error": "Mcp-Session-Id başlığı gerekli." }).to_string(),
            ));
            return;
        };
        let removed = mcp_sessions
            .lock()
            .map(|mut guard| guard.remove(&session_id))
            .unwrap_or(false);
        if removed {
            let _ = req.respond(Response::empty(StatusCode(204)));
        } else {
            let _ = req.respond(json_response(
                404,
                json!({ "error": "MCP oturumu bulunamadı." }).to_string(),
            ));
        }
        return;
    }

    if method == Method::Post && (path == "/rpc" || path == "/mcp") {
        if let Some(len) = req.body_length() {
            if len > MAX_RPC_BODY_BYTES {
                let _ = req.respond(json_response(
                    413,
                    json!({ "error": "İstek gövdesi çok büyük." }).to_string(),
                ));
                return;
            }
        }
        let mut raw = String::new();
        let mut limited = req.as_reader().take((MAX_RPC_BODY_BYTES + 1) as u64);
        if limited.read_to_string(&mut raw).is_err() {
            let _ = req.respond(json_response(
                400,
                json!({ "error": "İstek gövdesi okunamadı." }).to_string(),
            ));
            return;
        }
        if raw.len() > MAX_RPC_BODY_BYTES {
            let _ = req.respond(json_response(
                413,
                json!({ "error": "İstek gövdesi çok büyük." }).to_string(),
            ));
            return;
        }
        if path == "/mcp" {
            handle_mcp_streamable(req, &raw, db, indexer, mcp_sessions);
        } else {
            let resp_body = handle_rpc(db, indexer, &raw);
            let _ = req.respond(json_response(200, resp_body));
        }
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
    let nosniff = Header::from_bytes(&b"X-Content-Type-Options"[..], &b"nosniff"[..]).unwrap();
    let deny = Header::from_bytes(&b"X-Frame-Options"[..], &b"DENY"[..]).unwrap();
    let referrer = Header::from_bytes(&b"Referrer-Policy"[..], &b"no-referrer"[..]).unwrap();
    Response::from_string(body)
        .with_status_code(StatusCode(status))
        .with_header(ct)
        .with_header(cc)
        .with_header(cn)
        .with_header(nosniff)
        .with_header(deny)
        .with_header(referrer)
}

fn json_response(status: u16, body: String) -> Response<std::io::Cursor<Vec<u8>>> {
    let ct = Header::from_bytes(
        &b"Content-Type"[..],
        &b"application/json; charset=utf-8"[..],
    )
    .unwrap();
    let cc = Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap();
    let cn = Header::from_bytes(&b"Connection"[..], &b"close"[..]).unwrap();
    let nosniff = Header::from_bytes(&b"X-Content-Type-Options"[..], &b"nosniff"[..]).unwrap();
    Response::from_string(body)
        .with_status_code(StatusCode(status))
        .with_header(ct)
        .with_header(cc)
        .with_header(cn)
        .with_header(nosniff)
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

fn mcp_tools_value() -> Value {
    json!([
        {
            "name": "mimoscan.v1.status",
            "description": "Get search engine status and indexed file count",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "mimoscan.v1.search",
            "description": "Full-text search across indexed documents",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "limit": { "type": "integer" },
                    "offset": { "type": "integer" },
                    "filterDir": { "type": "string" },
                    "useRegex": { "type": "boolean" },
                    "fileCategory": { "type": "string" },
                    "extension": { "type": "string" }
                },
                "required": ["query"]
            }
        },
        {
            "name": "mimoscan.v1.getFragmentAll",
            "description": "Get all matching fragments for a fid",
            "inputSchema": {
                "type": "object",
                "properties": { "fid": { "type": "string" }, "query": { "type": "string" } },
                "required": ["fid", "query"]
            }
        },
        {
            "name": "mimoscan.v1.getText",
            "description": "Get raw indexed text by fid",
            "inputSchema": {
                "type": "object",
                "properties": { "fid": { "type": "string" } },
                "required": ["fid"]
            }
        },
        {
            "name": "mimoscan.listIndexRoots",
            "description": "List configured index root directories",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "mimoscan.v1.syncIndex",
            "description": "Trigger incremental background index sync",
            "inputSchema": { "type": "object", "properties": {} }
        }
    ])
}

/// MCP Streamable HTTP (2025-06-18 / 2025-03-26 / 2024-11-05) uç noktası.
fn handle_mcp_streamable(
    req: tiny_http::Request,
    raw: &str,
    db: &Arc<IndexDb>,
    indexer: &Arc<IndexerService>,
    sessions: &Arc<Mutex<McpSessionStore>>,
) {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        let _ = req.respond(json_response(
            400,
            json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": "Parse error" }
            })
            .to_string(),
        ));
        return;
    };
    let id = val.get("id").cloned();
    let method = val.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = val.get("params").cloned().unwrap_or_else(|| json!({}));

    if method == "initialize" {
        let client_version = params.get("protocolVersion").and_then(|v| v.as_str());
        let protocol = negotiate_mcp_protocol(client_version);
        let session_id = sessions.lock().ok().map(|mut g| g.create(&protocol));
        let Some(session_id) = session_id else {
            let _ = req.respond(json_response(
                500,
                json!({ "error": "MCP oturumu oluşturulamadı." }).to_string(),
            ));
            return;
        };
        let result = json!({
            "protocolVersion": protocol,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "mimoscan-mcp", "version": env!("CARGO_PKG_VERSION") },
            "instructions": "MimoScan local full-text search server. Use mimoscan.v1.search and other mimoscan.* tools."
        });
        let body = json!({
            "jsonrpc": "2.0",
            "id": id.unwrap_or(Value::Null),
            "result": result
        })
        .to_string();
        let _ = req.respond(json_with_headers(
            200,
            body,
            vec![
                ("Mcp-Session-Id".to_string(), session_id),
                ("MCP-Protocol-Version".to_string(), protocol),
            ],
        ));
        return;
    }

    let Some(session_id) = header_value(&req, "Mcp-Session-Id") else {
        let _ = req.respond(json_response(
            400,
            json!({ "error": "Mcp-Session-Id başlığı gerekli. Önce initialize isteği gönderin." })
                .to_string(),
        ));
        return;
    };
    let session_protocol = sessions.lock().ok().and_then(|mut g| g.touch(&session_id));
    let Some(session_protocol) = session_protocol else {
        let _ = req.respond(json_response(
            404,
            json!({ "error": "MCP oturumu bulunamadı veya süresi doldu." }).to_string(),
        ));
        return;
    };

    if let Some(proto_hdr) = header_value(&req, "MCP-Protocol-Version") {
        if !MCP_SUPPORTED_VERSIONS.contains(&proto_hdr.as_str()) || proto_hdr != session_protocol {
            let _ = req.respond(json_response(
                400,
                json!({ "error": "Desteklenmeyen veya oturumla uyuşmayan MCP-Protocol-Version başlığı." })
                    .to_string(),
            ));
            return;
        }
    }

    // JSON-RPC bildirimleri (id yok) → 202 Accepted, gövdesiz
    let Some(id) = id else {
        let _ = req.respond(Response::empty(StatusCode(202)));
        return;
    };

    let response_result: Result<Value, (i32, String)> = match method {
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": mcp_tools_value() })),
        "tools/call" => {
            let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match dispatch_method(db, indexer, name, &args) {
                Ok(res) => Ok(json!({
                    "content": [{
                        "type": "text",
                        "text": serde_json::to_string_pretty(&res).unwrap_or_default()
                    }],
                    "isError": false
                })),
                Err(msg) => Ok(json!({
                    "isError": true,
                    "content": [{ "type": "text", "text": msg }]
                })),
            }
        }
        other => Err((-32601, format!("Method not found: {other}"))),
    };

    let body = match response_result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string(),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        })
        .to_string(),
    };
    let _ = req.respond(json_with_headers(
        200,
        body,
        vec![("MCP-Protocol-Version".to_string(), session_protocol)],
    ));
}

fn dispatch_method(
    db: &Arc<IndexDb>,
    indexer: &Arc<IndexerService>,
    method: &str,
    params: &Value,
) -> Result<Value, String> {
    match method {
        "mimoscan.v1.status"
        | "anytxt.v1.status"
        | "ATRpcServer.Searcher.V1.IsSearchEngineStarted" => {
            let (indexed_files, total_bytes, root_count) = db.get_stats()?;
            Ok(json!({
                "started": true,
                "app": "MimoScan",
                "version": env!("CARGO_PKG_VERSION"),
                "indexedFiles": indexed_files,
                "totalBytes": total_bytes,
                "rootCount": root_count,
                "watcherActive": indexer.is_watcher_active(),
                "progress": indexer.progress_snapshot(),
            }))
        }
        "mimoscan.listIndexRoots" | "anytxt_list_index_roots" => {
            let roots = db.list_roots()?;
            Ok(serde_json::to_value(roots).map_err(|e| e.to_string())?)
        }
        "mimoscan.v1.search"
        | "mimoscan.v1.getResult"
        | "anytxt.v1.search"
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
        "mimoscan.v1.getFragment"
        | "anytxt.v1.getFragment"
        | "ATRpcServer.Searcher.V1.GetFragment" => {
            let fid = params.get("fid").and_then(|v| v.as_str()).unwrap_or("");
            let query = params.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let res = db.get_fragments(fid, query, 5, false)?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "mimoscan.v1.getFragmentAll"
        | "anytxt.v1.getFragmentAll"
        | "ATRpcServer.Searcher.V1.GetFragmentAll" => {
            let fid = params.get("fid").and_then(|v| v.as_str()).unwrap_or("");
            let query = params.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let res = db.get_fragments(fid, query, 500, false)?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "mimoscan.v1.getText" | "anytxt.v1.getText" | "ATRpcServer.Searcher.V1.GetRawTextByFID" => {
            let fid = params.get("fid").and_then(|v| v.as_str()).unwrap_or("");
            let res = db.get_raw_text_by_fid(fid)?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "mimoscan.v1.syncIndex" | "anytxt.v1.syncIndex" | "ATRpcServer.Searcher.V1.SyncIndex" => {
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
<title>MimoScan Web __MIMOSCAN_VERSION__ — Uzaktan Arama & İndirme</title>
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
  .dl { text-decoration: none; background: #10b981; color: #052e16; font-weight: 600; padding: 6px 10px; border-radius: 6px; font-size: 12px; border: none; cursor: pointer; }
  .pv { background: #334155; color: #fff; padding: 6px 10px; border-radius: 6px; border: none; font-size: 12px; cursor: pointer; }
  dialog { background: var(--card); color: var(--text); border: 1px solid var(--border); border-radius: 12px; max-width: 820px; width: 92vw; max-height: 82vh; }
  dialog::backdrop { background: rgba(0,0,0,0.7); }
  pre { white-space: pre-wrap; word-break: break-word; background: #0f172a; padding: 12px; border-radius: 8px; max-height: 60vh; overflow: auto; font-size: 12px; }
</style>
</head>
<body>
<div class="wrap">
  <header>
    <div>
      <h1>MimoScan Web <span style="font-size:12px;color:#93c5fd">__MIMOSCAN_VERSION__</span></h1>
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
const authHeaders = () => { const t = tok(); return t ? { 'X-MimoScan-Token': t } : {}; };
function fmtBytes(b){ if(b<1024)return b+' B'; if(b<1048576)return (b/1024).toFixed(1)+' KB'; return (b/1048576).toFixed(2)+' MB'; }
function fmtDate(ms){ return ms ? new Date(ms).toLocaleString() : '-'; }
async function doSearch(){
  const q = $('q').value.trim();
  if(!q){ $('list').innerHTML=''; $('meta').textContent='Arama yapmak için terim girin...'; return; }
  $('meta').textContent = 'Aranıyor...';
  try {
    const p = new URLSearchParams({ q, cat: $('cat').value, regex: $('rx').checked ? '1':'0', limit: '60' });
    const r = await fetch('/api/search?' + p.toString(), { headers: authHeaders() });
    const d = await r.json().catch(() => ({ error: 'Sunucu yanıtı okunamadı (' + r.status + ')' }));
    if(!r.ok && !d.error) d.error = 'İstek başarısız (' + r.status + ')';
    if(d.error){ $('meta').textContent = d.error; $('list').innerHTML=''; return; }
    if(d.queryError){ $('meta').textContent = d.queryError; $('list').innerHTML=''; return; }
    $('meta').textContent = d.totalHits + ' sonuç bulundu (' + d.elapsedMs + ' ms)';
    $('list').innerHTML = d.records.map(rec => {
      return `<div class="card">
        <div class="card-top">
          <span class="name">${escapeHtml(rec.name)} <small style="color:#94a3b8">(.${escapeHtml(rec.ext)})</small></span>
          <div class="actions">
            <button class="pv" data-fid="${escapeHtml(rec.fid)}" data-name="${escapeHtml(rec.name)}">Önizle</button>
            <button class="dl" data-fid="${escapeHtml(rec.fid)}" data-name="${escapeHtml(rec.name)}">İndir</button>
          </div>
        </div>
        <div class="info">${escapeHtml(rec.file)} • ${fmtBytes(rec.size)} • Son Güncelleme: ${fmtDate(rec.lastModify)}</div>
        ${rec.snipset ? `<div class="snip">${escapeHtml(rec.snipset)}</div>` : ''}
      </div>`;
    }).join('');
  } catch (err) {
    $('meta').textContent = 'Arama hatası: ' + err;
  }
}
async function previewFile(fid, name){
  const p = new URLSearchParams({ fid });
  $('dlgTitle').textContent = name; $('dlgBody').textContent = 'Yükleniyor...'; $('dlg').showModal();
  try {
    const r = await fetch('/api/preview?' + p.toString(), { headers: authHeaders() });
    const d = await r.json().catch(() => ({ error: 'Yanıt okunamadı (' + r.status + ')' }));
    $('dlgBody').textContent = d.error || d.text || '(Boş)';
  } catch (err) {
    $('dlgBody').textContent = 'Hata: ' + err;
  }
}
async function downloadFile(fid, name){
  try {
    const p = new URLSearchParams({ fid });
    const r = await fetch('/download?' + p.toString(), { headers: authHeaders() });
    if(!r.ok){
      const d = await r.json().catch(() => ({}));
      alert(d.error || 'İndirme başarısız (' + r.status + ')');
      return;
    }
    const blob = await r.blob();
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url; a.download = name || 'download';
    document.body.appendChild(a); a.click(); a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
  } catch (err) {
    alert('İndirme hatası: ' + err);
  }
}
function escapeHtml(s){ return String(s||'').replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c])); }
$('f').addEventListener('submit', e => { e.preventDefault(); doSearch(); });
$('list').addEventListener('click', e => {
  const btn = e.target instanceof Element ? e.target.closest('button[data-fid]') : null;
  if(!btn) return;
  const fid = btn.dataset.fid; const name = btn.dataset.name || '';
  if(btn.classList.contains('pv')) previewFile(fid, name);
  else if(btn.classList.contains('dl')) downloadFile(fid, name);
});
</script>
</body>
</html>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_headers_and_constant_time_compare() {
        assert_eq!(
            token_from_header("X-MimoScan-Token", " secret "),
            Some("secret".to_string())
        );
        assert_eq!(
            token_from_header("Authorization", "Bearer abc123"),
            Some("abc123".to_string())
        );
        assert_eq!(
            token_from_header("Authorization", "bearer xyz"),
            Some("xyz".to_string())
        );
        assert_eq!(token_from_header("Authorization", "Basic abc"), None);
        assert_eq!(token_from_header("X-MimoScan-Token", "   "), None);
        assert!(constant_time_eq("token123", "token123"));
        assert!(!constant_time_eq("token123", "token124"));
        assert!(!constant_time_eq("short", "longer"));
        assert!(token_matches(None, ""));
        assert!(!token_matches(None, "secret"));
        assert!(!token_matches(Some("wrong"), "secret"));
        assert!(token_matches(Some("secret"), "secret"));
    }

    #[test]
    fn rate_limiter_blocks_burst_then_allows_other_ip() {
        let limiter = RateLimiter::new();
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        let other: IpAddr = "127.0.0.2".parse().unwrap();
        for _ in 0..(RATE_CAPACITY as usize) {
            assert!(limiter.allow(ip));
        }
        assert!(!limiter.allow(ip));
        assert!(limiter.allow(other));
    }

    #[test]
    fn mcp_protocol_negotiation_and_sessions() {
        assert_eq!(negotiate_mcp_protocol(Some("2025-03-26")), "2025-03-26");
        assert_eq!(
            negotiate_mcp_protocol(Some("1999-01-01")),
            MCP_LATEST_VERSION
        );
        assert_eq!(negotiate_mcp_protocol(None), MCP_LATEST_VERSION);

        let mut store = McpSessionStore::default();
        let a = store.create("2025-06-18");
        let b = store.create("2024-11-05");
        assert_ne!(a, b);
        assert_eq!(store.touch(&a).as_deref(), Some("2025-06-18"));
        assert_eq!(store.touch("missing"), None);
        assert!(store.remove(&b));
        assert!(store.touch(&b).is_none());
        assert!(store.touch(&a).is_some());
    }

    #[test]
    fn mcp_tools_use_mimoscan_names() {
        let tools = mcp_tools_value();
        let arr = tools.as_array().expect("tools array");
        assert!(arr.len() >= 6);
        for tool in arr {
            let name = tool.get("name").and_then(|v| v.as_str()).unwrap_or("");
            assert!(name.starts_with("mimoscan."), "tool name: {name}");
        }
    }

    #[test]
    fn validates_http_tokens_for_lan_exposure() {
        assert!(validate_http_config(false, true, "").is_ok());
        assert!(validate_http_config(true, false, "").is_ok());
        assert!(validate_http_config(true, true, "").is_err());
        assert!(validate_http_config(true, true, "short").is_err());
        assert!(validate_http_config(true, true, "guclu-parola-123").is_ok());
        assert!(validate_http_config(true, false, "abc").is_err());
        assert!(validate_http_config(true, false, "abcd").is_ok());
    }
}
