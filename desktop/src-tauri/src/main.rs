#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod integration_registry;
mod native_session;
mod native_transport;
#[cfg(target_os = "macos")]
mod native_cookie_macos;

use serde::Serialize;
use std::{
    collections::HashMap,
    env,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{atomic::{AtomicU64, Ordering}, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{Emitter, Manager, State};
use tauri_plugin_deep_link::DeepLinkExt;
use wait_timeout::ChildExt;

const TARGET_GAME_PACKAGE: &str = "com.myretirementtime.wdylsg";
static NEXT_BROWSER_POPUP_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_BROWSER_POPUP_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

struct PendingBrowserPopup {
    source_label: String,
    origin: String,
    target: url::Url,
    created_at: Instant,
}

static PENDING_BROWSER_POPUPS: OnceLock<Mutex<HashMap<String, PendingBrowserPopup>>> = OnceLock::new();

fn pending_browser_popups() -> &'static Mutex<HashMap<String, PendingBrowserPopup>> {
    PENDING_BROWSER_POPUPS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn store_pending_browser_popup(
    source_label: &str,
    origin: &str,
    target: &url::Url,
) -> Option<String> {
    if !matches!(target.scheme(), "http" | "https" | "mailto" | "tel" | "weixin") {
        return None;
    }
    let mut pending = pending_browser_popups().lock().ok()?;
    pending.retain(|_, item| item.created_at.elapsed() <= Duration::from_secs(60));
    if pending.len() >= 64 {
        return None;
    }
    let request_id = format!(
        "popup-request-{}",
        NEXT_BROWSER_POPUP_REQUEST_ID.fetch_add(1, Ordering::Relaxed)
    );
    pending.insert(request_id.clone(), PendingBrowserPopup {
        source_label: source_label.to_string(),
        origin: origin.to_string(),
        target: target.clone(),
        created_at: Instant::now(),
    });
    Some(request_id)
}

fn take_pending_browser_popup(
    pending: &mut HashMap<String, PendingBrowserPopup>,
    source_label: &str,
    request_id: &str,
) -> Option<PendingBrowserPopup> {
    let item = pending.remove(request_id)?;
    if item.source_label != source_label
        || item.created_at.elapsed() > Duration::from_secs(60)
        || !browser_label_matches_origin(source_label, &item.origin)
    {
        return None;
    }
    Some(item)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AdbDevice {
    serial: String,
    state: String,
    model: Option<String>,
    product: Option<String>,
    device: Option<String>,
    transport_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AdbDeviceDetails {
    serial: String,
    model: Option<String>,
    android_version: Option<String>,
    screen_resolution: Option<String>,
    foreground_activity: Option<String>,
    game_installed: bool,
    game_apk_path: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AdbSnapshot {
    available: bool,
    adb_path: Option<String>,
    version: Option<String>,
    devices: Vec<AdbDevice>,
    error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScrcpyStatus {
    available: bool,
    path: Option<String>,
    running_serials: Vec<String>,
}

#[derive(Default)]
struct ScrcpyProcessManager {
    children: Mutex<HashMap<String, Child>>,
}

impl Drop for ScrcpyProcessManager {
    fn drop(&mut self) {
        if let Ok(children) = self.children.get_mut() {
            for child in children.values_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

fn adb_name() -> &'static str {
    if cfg!(target_os = "windows") { "adb.exe" } else { "adb" }
}

fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

fn scrcpy_name() -> &'static str {
    if cfg!(target_os = "windows") { "scrcpy.exe" } else { "scrcpy" }
}

fn find_scrcpy() -> Option<PathBuf> {
    if let Some(configured) = env::var_os("SCRCPY_PATH") {
        let candidate = PathBuf::from(configured);
        if is_executable_file(&candidate) { return Some(candidate); }
    }
    let name = scrcpy_name();
    if let Some(path) = env::var_os("PATH") {
        for directory in env::split_paths(&path) {
            let candidate = directory.join(name);
            if is_executable_file(&candidate) { return Some(candidate); }
        }
    }
    #[cfg(target_os = "macos")]
    for candidate in ["/opt/homebrew/bin/scrcpy", "/usr/local/bin/scrcpy"] {
        let path = PathBuf::from(candidate);
        if is_executable_file(&path) { return Some(path); }
    }
    #[cfg(target_os = "linux")]
    for candidate in ["/usr/bin/scrcpy", "/usr/local/bin/scrcpy"] {
        let path = PathBuf::from(candidate);
        if is_executable_file(&path) { return Some(path); }
    }
    None
}

fn find_adb() -> Option<PathBuf> {
    let name = adb_name();
    for key in ["ANDROID_SDK_ROOT", "ANDROID_HOME"] {
        if let Some(root) = env::var_os(key) {
            let candidate = PathBuf::from(root).join("platform-tools").join(name);
            if is_executable_file(&candidate) { return Some(candidate); }
        }
    }
    if let Some(path) = env::var_os("PATH") {
        for directory in env::split_paths(&path) {
            let candidate = directory.join(name);
            if is_executable_file(&candidate) { return Some(candidate); }
        }
    }
    None
}

fn run_adb_with_timeout(adb: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut child = Command::new(adb)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("无法启动 ADB：{e}"))?;

    // Drain both pipes concurrently so verbose commands (for example dumpsys)
    // cannot block on a full OS pipe while the parent waits for process exit.
    let stdout_reader = child.stdout.take().map(|mut pipe| std::thread::spawn(move || {
        let mut value = String::new();
        let _ = pipe.read_to_string(&mut value);
        value
    }));
    let stderr_reader = child.stderr.take().map(|mut pipe| std::thread::spawn(move || {
        let mut value = String::new();
        let _ = pipe.read_to_string(&mut value);
        value
    }));

    match child.wait_timeout(timeout).map_err(|e| format!("等待 ADB 失败：{e}"))? {
        Some(status) => {
            let stdout = stdout_reader.and_then(|handle| handle.join().ok()).unwrap_or_default();
            let stderr = stderr_reader.and_then(|handle| handle.join().ok()).unwrap_or_default();
            if status.success() { Ok(stdout) }
            else {
                let detail = stderr.trim();
                Err(if detail.is_empty() { format!("ADB 命令退出：{status}") } else { detail.to_string() })
            }
        }
        None => {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(handle) = stdout_reader { let _ = handle.join(); }
            if let Some(handle) = stderr_reader { let _ = handle.join(); }
            Err(format!("ADB 命令超时（{} 秒）", timeout.as_secs()))
        }
    }
}

fn run_adb(adb: &Path, args: &[&str]) -> Result<String, String> {
    run_adb_with_timeout(adb, args, Duration::from_secs(8))
}


fn parse_browser_url(value: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(value.trim()).map_err(|_| "网址格式无效。".to_string())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("浏览器仅允许打开 HTTP 或 HTTPS 网页。".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("网址缺少主机名。".to_string());
    }
    Ok(parsed)
}

fn sanitize_browser_event_url(url: &url::Url) -> String {
    const SENSITIVE_QUERY_KEYS: &[&str] = &[
        "code", "auth_code", "code_verifier", "state", "nonce", "token",
        "access_token", "refresh_token", "id_token", "oauth_token",
        "auth", "authorization", "ticket", "handoff", "session", "session_id",
        "jwt", "secret", "client_secret", "api_key", "key", "signature", "sig",
    ];

    let mut safe = url.clone();
    let _ = safe.set_username("");
    let _ = safe.set_password(None);
    safe.set_fragment(None);

    let retained: Vec<(String, String)> = url.query_pairs()
        .filter(|(key, _)| !SENSITIVE_QUERY_KEYS.iter().any(|sensitive| key.eq_ignore_ascii_case(sensitive)))
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();

    safe.set_query(None);
    if !retained.is_empty() {
        safe.query_pairs_mut().extend_pairs(
            retained.iter().map(|(key, value)| (key.as_str(), value.as_str()))
        );
    }
    safe.to_string()
}

fn browser_profile_id(origin: &str) -> [u8; 16] {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(origin.as_bytes());
    let mut profile = [0_u8; 16];
    profile.copy_from_slice(&digest[..16]);
    profile
}

#[derive(Clone)]
struct PendingBrowserOAuth {
    state: String,
    redirect_uri: url::Url,
    integration_id: String,
    integration_version: u64,
    integration_origin: String,
    exchange_endpoint: String,
    session_bootstrap_endpoint: String,
    profile_id: [u8; 16],
    callback_seen: bool,
    handoff_ticket: Option<String>,
    handoff_received_at: Option<Instant>,
    created_at: Instant,
}

struct PendingHandoffRedemption {
    label: String,
    state: String,
    ticket: String,
    integration_id: String,
    integration_version: u64,
    origin: String,
    exchange_endpoint: String,
    session_bootstrap_endpoint: String,
    profile_id: [u8; 16],
}

static PENDING_BROWSER_OAUTH: OnceLock<Mutex<HashMap<String, PendingBrowserOAuth>>> = OnceLock::new();

fn pending_browser_oauth() -> &'static Mutex<HashMap<String, PendingBrowserOAuth>> {
    PENDING_BROWSER_OAUTH.get_or_init(|| Mutex::new(HashMap::new()))
}

fn single_query_value<'a>(url: &'a url::Url, key: &str) -> Option<String> {
    let values: Vec<String> = url.query_pairs()
        .filter(|(name, _)| name.as_ref() == key)
        .map(|(_, value)| value.into_owned())
        .collect();
    if values.len() == 1 { values.into_iter().next() } else { None }
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    if left.len() != right.len() { return false; }
    left.as_bytes().iter().zip(right.as_bytes())
        .fold(0_u8, |difference, (a, b)| difference | (*a ^ *b)) == 0
}

/// Website-issued handoff tickets use an opaque base64url token alphabet.
/// Reject whitespace, percent-decoded separators and control characters before
/// the value can enter any native redemption path.
fn is_opaque_handoff_ticket(value: &str) -> bool {
    (32..=2048).contains(&value.len())
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
        })
}

fn redirect_target_matches(expected: &url::Url, actual: &url::Url) -> bool {
    if expected.scheme() != "https"
        || actual.scheme() != "https"
        || expected.origin() != actual.origin()
        || expected.path() != actual.path()
        || !expected.username().is_empty()
        || expected.password().is_some()
        || !actual.username().is_empty()
        || actual.password().is_some()
        || actual.fragment().is_some()
    {
        return false;
    }

    expected.query_pairs().all(|(key, value)| {
        let matches: Vec<String> = actual.query_pairs()
            .filter(|(actual_key, actual_value)| actual_key.as_ref() == key.as_ref() && actual_value.as_ref() == value.as_ref())
            .map(|(_, actual_value)| actual_value.into_owned())
            .collect();
        matches.len() == 1
    })
}

fn browser_label_matches_origin(label: &str, origin: &str) -> bool {
    let profile_key = browser_window_label(&browser_profile_id(origin))
        .trim_start_matches("gamepilot-web-")
        .to_string();
    if label == format!("gamepilot-web-{profile_key}") {
        return true;
    }
    let popup_prefix = format!("gamepilot-popup-{profile_key}-");
    label.strip_prefix(&popup_prefix)
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit()))
}

fn pending_integration_matches(
    pending: &PendingBrowserOAuth,
    current: &integration_registry::SiteIntegration,
) -> bool {
    pending.integration_id == current.id
        && pending.integration_version == current.version
        && pending.integration_origin == current.origin
        && pending.exchange_endpoint == current.exchange_endpoint
        && pending.session_bootstrap_endpoint == current.session_bootstrap_endpoint
        && pending.profile_id == browser_profile_id(&current.origin)
}

fn inspect_browser_oauth_navigation<F>(
    label: &str,
    target: &url::Url,
    mut resolve_integration: F,
) -> Option<&'static str>
where
    F: FnMut(&str) -> Option<integration_registry::SiteIntegration>,
{
    let mut pending = pending_browser_oauth().lock().ok()?;

    if let Some(current) = pending.get(label).cloned() {
        let Some(integration) = resolve_integration(&current.integration_origin) else {
            pending.remove(label);
            return Some("integration_changed");
        };
        if !pending_integration_matches(&current, &integration)
            || !browser_label_matches_origin(label, &integration.origin)
        {
            pending.remove(label);
            return Some("integration_changed");
        }

        let expired = current.created_at.elapsed() > Duration::from_secs(600);
        if expired {
            let redirect_matches = redirect_target_matches(&current.redirect_uri, target);
            if redirect_matches {
                pending.remove(label);
                return Some("expired");
            }
            pending.remove(label);
        } else if redirect_target_matches(&current.redirect_uri, target) {
            if current.callback_seen {
                return None;
            }
            let callback_state = single_query_value(target, "state");
            if !callback_state.as_deref().is_some_and(|value| constant_time_eq(&current.state, value)) {
                pending.remove(label);
                return Some("state_mismatch");
            }
            if target.query_pairs().any(|(key, _)| key.as_ref() == "error") {
                pending.remove(label);
                return Some("provider_error");
            }
            if single_query_value(target, "code").is_none() {
                pending.remove(label);
                return Some("missing_code");
            }
            let Some(current) = pending.get_mut(label) else { return None; };
            current.callback_seen = true;
            return Some("validated");
        }
    }

    if target.scheme() != "https"
        || single_query_value(target, "response_type").as_deref() != Some("code")
    {
        return None;
    }

    let state = single_query_value(target, "state")?;
    if state.is_empty() || state.len() > 512 { return None; }
    let redirect_value = single_query_value(target, "redirect_uri")?;
    let redirect_uri = url::Url::parse(&redirect_value).ok()?;
    if redirect_uri.scheme() != "https"
        || !redirect_uri.username().is_empty()
        || redirect_uri.password().is_some()
        || redirect_uri.fragment().is_some()
    {
        return None;
    }

    let integration_origin = redirect_uri.origin().ascii_serialization();
    let integration = resolve_integration(&integration_origin)?;
    if integration.origin != integration_origin
        || !browser_label_matches_origin(label, &integration.origin)
    {
        return None;
    }

    // Expired transactions are not useful and must not accumulate when
    // browser windows are abandoned without a matching deep-link callback.
    pending.retain(|_, item| item.created_at.elapsed() <= Duration::from_secs(600));

    let profile_id = browser_profile_id(&integration.origin);
    pending.insert(label.to_string(), PendingBrowserOAuth {
        state,
        redirect_uri,
        integration_id: integration.id,
        integration_version: integration.version,
        integration_origin: integration.origin,
        exchange_endpoint: integration.exchange_endpoint,
        session_bootstrap_endpoint: integration.session_bootstrap_endpoint,
        profile_id,
        callback_seen: false,
        handoff_ticket: None,
        handoff_received_at: None,
        created_at: Instant::now(),
    });
    Some("authorization_started")
}

fn clear_browser_oauth(label: &str) {
    if let Ok(mut pending) = pending_browser_oauth().lock() {
        // Removing the transaction drops any unredeemed ticket held in memory.
        pending.remove(label);
    }
}

fn consume_pending_handoff<F>(
    pending: &mut HashMap<String, PendingBrowserOAuth>,
    state: &str,
    ticket: &str,
    mut resolve_integration: F,
) -> Option<(String, &'static str)>
where
    F: FnMut(&str) -> Option<integration_registry::SiteIntegration>,
{
    let matches: Vec<String> = pending.iter()
        .filter(|(_, item)| constant_time_eq(&item.state, state))
        .map(|(label, _)| label.clone())
        .collect();
    if matches.len() != 1 {
        return None;
    }

    let label = matches.into_iter().next()?;
    let candidate = pending.get(&label)?;
    if candidate.created_at.elapsed() > Duration::from_secs(600) {
        pending.remove(&label);
        return Some((label, "expired"));
    }

    let Some(integration) = resolve_integration(&candidate.integration_origin) else {
        pending.remove(&label);
        return Some((label, "integration_changed"));
    };
    if !pending_integration_matches(candidate, &integration)
        || !browser_label_matches_origin(&label, &integration.origin)
    {
        pending.remove(&label);
        return Some((label, "integration_changed"));
    }

    // The opaque credential remains in this Rust-owned transaction. It is never
    // included in Tauri events or exposed to React/WebView JavaScript.
    let current = pending.get_mut(&label)?;
    if current.handoff_ticket.is_some() {
        return None;
    }
    current.handoff_ticket = Some(ticket.to_string());
    current.handoff_received_at = Some(Instant::now());
    Some((label, "handoff_received"))
}

fn take_pending_handoff_redemption<F>(
    pending: &mut HashMap<String, PendingBrowserOAuth>,
    label: &str,
    mut resolve_integration: F,
) -> Option<PendingHandoffRedemption>
where
    F: FnMut(&str) -> Option<integration_registry::SiteIntegration>,
{
    let current = pending.get(label)?;
    if current.created_at.elapsed() > Duration::from_secs(600)
        || current.handoff_received_at?.elapsed() > Duration::from_secs(120)
    {
        pending.remove(label);
        return None;
    }
    let integration_origin = current.integration_origin.clone();
    let integration = match resolve_integration(&integration_origin) {
        Some(integration) => integration,
        None => {
            pending.remove(label);
            return None;
        }
    };

    let current = pending.get(label)?;
    if !pending_integration_matches(current, &integration)
        || !browser_label_matches_origin(label, &integration.origin)
    {
        pending.remove(label);
        return None;
    }

    let current = pending.remove(label)?;
    Some(PendingHandoffRedemption {
        label: label.to_string(),
        state: current.state,
        ticket: current.handoff_ticket?,
        integration_id: current.integration_id,
        integration_version: current.integration_version,
        origin: current.integration_origin,
        exchange_endpoint: current.exchange_endpoint,
        session_bootstrap_endpoint: current.session_bootstrap_endpoint,
        profile_id: current.profile_id,
    })
}

/// Accepts only a website-issued, opaque handoff ticket. OAuth codes and tokens
/// are deliberately not accepted by the app-link endpoint.
fn consume_gamepilot_oauth_handoff<F>(
    target: &url::Url,
    resolve_integration: F,
) -> Option<(String, &'static str)>
where
    F: FnMut(&str) -> Option<integration_registry::SiteIntegration>,
{
    if target.scheme() != "gamepilot"
        || target.host_str() != Some("oauth")
        || target.path() != "/return"
        || !target.username().is_empty()
        || target.password().is_some()
        || target.fragment().is_some()
        || target.query_pairs().count() != 2
        || target.query_pairs().any(|(key, _)| key.as_ref() == "code" || key.as_ref() == "access_token")
    {
        return None;
    }

    let state = single_query_value(target, "state")?;
    let handoff = single_query_value(target, "handoff")?;
    if state.is_empty() || state.len() > 512 || !is_opaque_handoff_ticket(&handoff) {
        return None;
    }

    let mut pending = pending_browser_oauth().lock().ok()?;
    consume_pending_handoff(&mut pending, &state, &handoff, resolve_integration)
}

fn handle_gamepilot_deep_link(app: &tauri::AppHandle, raw_url: &str) {
    let Ok(target) = url::Url::parse(raw_url) else { return; };
    let Some((label, status)) = consume_gamepilot_oauth_handoff(&target, |origin| {
        integration_registry::find_site_integration_by_origin(app, origin).ok().flatten()
    }) else { return; };

    let _ = app.emit(
        "gamepilot://browser-oauth-result",
        serde_json::json!({ "label": label, "status": status }),
    );
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn browser_window_label(profile: &[u8; 16]) -> String {
    let mut label = String::from("gamepilot-web-");
    for byte in profile.iter() {
        label.push_str(&format!("{byte:02x}"));
    }
    label
}

fn safe_download_filename(url: &url::Url) -> String {
    let raw = url.path_segments()
        .and_then(|mut segments| segments.next_back())
        .unwrap_or("");
    let sanitized: String = raw.chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
        .take(100)
        .collect();
    let cleaned = sanitized.trim_matches('.');
    if cleaned.is_empty() { "download.bin".to_string() } else { cleaned.to_string() }
}

fn browser_window_builder<'a>(
    app: &'a tauri::AppHandle,
    label: &'a str,
    url: url::Url,
    origin: &'a str,
) -> tauri::webview::WebviewWindowBuilder<'a, tauri::Wry, tauri::AppHandle> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let profile = browser_profile_id(origin);
    let builder = tauri::WebviewWindowBuilder::new(
        app,
        label,
        tauri::WebviewUrl::External(url),
    )
    .title(format!("GamePilot Web — {origin}"))
    .inner_size(1280.0, 840.0)
    .min_inner_size(640.0, 480.0);

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let builder = builder.profile_identifier(profile);

    let event_app = app.clone();
    let event_label = label.to_string();
    let builder = builder
        .on_page_load(move |_window, payload| {
            let _ = event_app.emit(
                "gamepilot://browser-page-load",
                serde_json::json!({
                    "label": event_label.clone(),
                    "url": sanitize_browser_event_url(payload.url())
                }),
            );
        })
        .on_new_window({
            let event_app = app.clone();
            let event_label = label.to_string();
            let event_origin = origin.to_string();
            move |popup_url, _features| {
                // Keep complete URLs native-only; expose a redacted preview and
                // a short-lived one-shot handle to the frontend.
                if let Some(request_id) = store_pending_browser_popup(
                    &event_label, &event_origin, &popup_url
                ) {
                    let _ = event_app.emit(
                        "gamepilot://browser-popup-request",
                        serde_json::json!({
                            "label": event_label.clone(),
                            "requestId": request_id,
                            "url": sanitize_browser_event_url(&popup_url)
                        }),
                    );
                }
                tauri::webview::NewWindowResponse::Deny
            }
        })
        .on_navigation({
            let event_app = app.clone();
            let event_label = label.to_string();
            let event_origin = origin.to_string();
            move |target| {
                if target.scheme() == "http" || target.scheme() == "https" {
                    if let Some(status) = inspect_browser_oauth_navigation(&event_label, target, |origin| {
                        integration_registry::find_site_integration_by_origin(&event_app, origin).ok().flatten()
                    }) {
                        if status != "authorization_started" {
                            let _ = event_app.emit(
                                "gamepilot://browser-oauth-result",
                                serde_json::json!({
                                    "label": event_label.clone(),
                                    "status": status
                                }),
                            );
                        }
                    }
                    true
                } else {
                    if let Some(request_id) = store_pending_browser_popup(
                        &event_label, &event_origin, target
                    ) {
                        let _ = event_app.emit(
                            "gamepilot://browser-external-link",
                            serde_json::json!({
                                "label": event_label.clone(),
                                "requestId": request_id,
                                "url": sanitize_browser_event_url(target)
                            }),
                        );
                    }
                    false
                }
            }
        });

    let download_dir = app.path().download_dir().ok();
    let download_label = label.to_string();
    builder.on_download(move |webview, event| {
        match event {
            tauri::webview::DownloadEvent::Requested { url, destination } => {
                let Some(directory) = download_dir.as_ref() else {
                    let _ = webview.emit("gamepilot://browser-download", serde_json::json!({
                        "label": download_label.clone(), "url": sanitize_browser_event_url(&url), "success": false, "message": "系统下载目录不可用"
                    }));
                    return false;
                };
                if let Err(error) = std::fs::create_dir_all(directory) {
                    let _ = webview.emit("gamepilot://browser-download", serde_json::json!({
                        "label": download_label.clone(), "url": sanitize_browser_event_url(&url), "success": false,
                        "message": format!("无法创建下载目录：{error}")
                    }));
                    return false;
                }
                let filename = safe_download_filename(&url);
                let nonce = SystemTime::now().duration_since(UNIX_EPOCH)
                    .unwrap_or_default().as_millis();
                let sequence = NEXT_BROWSER_POPUP_ID.fetch_add(1, Ordering::Relaxed);
                *destination = directory.join(format!("{nonce}-{sequence}-{filename}"));
                let _ = webview.emit("gamepilot://browser-download", serde_json::json!({
                    "label": download_label.clone(), "url": sanitize_browser_event_url(&url), "success": true, "message": "下载已开始，保存到系统下载目录"
                }));
                true
            }
            tauri::webview::DownloadEvent::Finished { url, path, success } => {
                let _ = webview.emit("gamepilot://browser-download", serde_json::json!({
                    "label": download_label.clone(),
                    "url": sanitize_browser_event_url(&url),
                    "success": success,
                    "path": path.map(|value| value.display().to_string()),
                    "message": if success { "下载完成" } else { "下载失败" }
                }));
                true
            }
            _ => false,
        }
    })
}

fn parse_external_url(value: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(value).map_err(|_| "外部链接格式无效。".to_string())?;
    match parsed.scheme() {
        "mailto" | "tel" | "weixin" => Ok(parsed),
        _ => Err("出于安全考虑，仅允许打开 mailto、tel 和官方微信 weixin 链接。".to_string()),
    }
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let parsed = parse_external_url(&url)?;
    tauri_plugin_opener::open_url(parsed.as_str(), None::<&str>)
        .map_err(|error| format!("无法交给系统应用打开：{error}"))
}

#[tauri::command]
async fn open_browser_popup_request(
    app: tauri::AppHandle,
    source_label: String,
    request_id: String,
) -> Result<String, String> {
    let request = {
        let mut pending = pending_browser_popups().lock()
            .map_err(|_| "网页弹窗请求暂不可用。".to_string())?;
        take_pending_browser_popup(&mut pending, &source_label, &request_id)
            .ok_or_else(|| "网页弹窗请求不存在、已消费或来源校验失败。".to_string())?
    };

    if matches!(request.target.scheme(), "mailto" | "tel" | "weixin") {
        let external = parse_external_url(request.target.as_str())?;
        tauri_plugin_opener::open_url(external.as_str(), None::<&str>)
            .map_err(|error| format!("无法交给系统应用打开：{error}"))?;
        return Ok("external".to_string());
    }

    let parsed = parse_browser_url(request.target.as_str())?;
    let origin_url = parse_browser_url(&request.origin)?;
    let normalized_origin = origin_url.origin().ascii_serialization();
    let id = NEXT_BROWSER_POPUP_ID.fetch_add(1, Ordering::Relaxed);
    let profile_key = browser_window_label(&browser_profile_id(&normalized_origin))
        .trim_start_matches("gamepilot-web-").to_string();
    let label = format!("gamepilot-popup-{profile_key}-{id}");
    browser_window_builder(&app, &label, parsed, &normalized_origin)
        .build()
        .map(|_| label)
        .map_err(|error| format!("创建弹窗失败：{error}"))
}

#[tauri::command]
async fn open_browser_url(app: tauri::AppHandle, url: String) -> Result<String, String> {
    let parsed = parse_browser_url(&url)?;
    let origin = parsed.origin().ascii_serialization();
    let label = browser_window_label(&browser_profile_id(&origin));
    if let Some(window) = app.get_webview_window(&label) {
        window.navigate(parsed).map_err(|error| format!("导航失败：{error}"))?;
        window.set_focus().map_err(|error| format!("无法聚焦浏览器窗口：{error}"))?;
        return Ok(label);
    }

    browser_window_builder(&app, &label, parsed, &origin)
        .build()
        .map(|_| label)
        .map_err(|error| format!("创建网页窗口失败：{error}"))
}

#[tauri::command]
fn browser_back(app: tauri::AppHandle, label: String) -> Result<(), String> {
    let window = app.get_webview_window(&label).ok_or("浏览器窗口尚未打开。")?;
    window.eval("history.back()").map_err(|error| format!("浏览器操作失败：{error}"))
}

#[tauri::command]
fn browser_forward(app: tauri::AppHandle, label: String) -> Result<(), String> {
    let window = app.get_webview_window(&label).ok_or("浏览器窗口尚未打开。")?;
    window.eval("history.forward()").map_err(|error| format!("浏览器操作失败：{error}"))
}

#[tauri::command]
fn browser_reload(app: tauri::AppHandle, label: String) -> Result<(), String> {
    let window = app.get_webview_window(&label).ok_or("浏览器窗口尚未打开。")?;
    window.eval("location.reload()").map_err(|error| format!("浏览器操作失败：{error}"))
}

#[tauri::command]
async fn clear_browser_profile(app: tauri::AppHandle, origin: String) -> Result<(), String> {
    let parsed = parse_browser_url(&origin)?;
    let normalized_origin = parsed.origin().ascii_serialization();
    let profile = browser_profile_id(&normalized_origin);
    let label = browser_window_label(&profile);

    clear_browser_oauth(&label);
    if let Some(window) = app.get_webview_window(&label) {
        window.close().map_err(|error| format!("关闭网站窗口失败：{error}"))?;
    }
    let popup_prefix = format!("gamepilot-popup-{}-", label.trim_start_matches("gamepilot-web-"));
    for (window_label, window) in app.webview_windows() {
        if window_label.starts_with(&popup_prefix) {
            clear_browser_oauth(&window_label);
            window.close().map_err(|error| format!("关闭网站弹窗失败：{error}"))?;
        }
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        // WebView2 releases profile files asynchronously after the last window closes.
        // Retry removal instead of reporting success while the profile still exists.
        let profiles = app.fetch_profile_identifiers().await
            .map_err(|error| format!("读取浏览器配置档失败：{error}"))?;
        if !profiles.contains(&profile) {
            return Ok(());
        }
        let mut last_error = None;
        for attempt in 0..6 {
            match app.remove_profile(profile).await {
                Ok(()) => return Ok(()),
                Err(error) => {
                    last_error = Some(error.to_string());
                    if attempt < 5 {
                        std::thread::sleep(Duration::from_millis(250));
                    }
                }
            }
        }
        return Err(format!(
            "网站窗口已关闭，但配置档删除失败：{}。请关闭其他 GamePilot 网页窗口后重试。",
            last_error.unwrap_or_else(|| "未知错误".to_string())
        ));
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = app;
        Err("当前平台不支持按网站删除独立浏览器配置档。".to_string())
    }
}

#[tauri::command]
async fn clear_all_browser_profiles(app: tauri::AppHandle) -> Result<usize, String> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let windows = app.webview_windows();
        for (label, window) in windows {
            if label.starts_with("gamepilot-web-") || label.starts_with("gamepilot-popup-") {
                clear_browser_oauth(&label);
                window.close().map_err(|error| format!("关闭网页窗口失败：{error}"))?;
            }
        }

        let profiles = app.fetch_profile_identifiers().await
            .map_err(|error| format!("读取浏览器配置档失败：{error}"))?;
        let mut removed = 0usize;
        for profile in profiles {
            let mut last_error = None;
            for attempt in 0..6 {
                match app.remove_profile(profile).await {
                    Ok(()) => {
                        removed += 1;
                        last_error = None;
                        break;
                    }
                    Err(error) => {
                        last_error = Some(error.to_string());
                        if attempt < 5 {
                            std::thread::sleep(Duration::from_millis(250));
                        }
                    }
                }
            }
            if let Some(error) = last_error {
                return Err(format!("已删除 {removed} 个配置档，仍有配置档删除失败：{error}"));
            }
        }
        Ok(removed)
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = app;
        Err("当前平台不支持批量删除独立浏览器配置档。".to_string())
    }
}

#[tauri::command]
fn close_browser_window(app: tauri::AppHandle, label: String) -> Result<(), String> {
    clear_browser_oauth(&label);
    if let Some(window) = app.get_webview_window(&label) {
        window.close().map_err(|error| format!("关闭浏览器窗口失败：{error}"))?;
    }
    Ok(())
}

#[tauri::command]
fn get_scrcpy_status(manager: State<'_, ScrcpyProcessManager>) -> ScrcpyStatus {
    let running_serials = manager.children.lock().map(|mut children| {
        children.retain(|_, child| child.try_wait().ok().flatten().is_none());
        children.keys().cloned().collect()
    }).unwrap_or_default();
    let path = find_scrcpy();
    ScrcpyStatus {
        available: path.is_some(),
        path: path.map(|value| value.display().to_string()),
        running_serials,
    }
}

#[tauri::command]
fn start_scrcpy(serial: String, manager: State<'_, ScrcpyProcessManager>) -> Result<String, String> {
    validate_device_serial(&serial)?;
    let adb = adb_executable()?;
    let devices_output = run_adb(&adb, &["devices", "-l"])?;
    let authorized = parse_devices(&devices_output).iter()
        .any(|device| device.serial == serial && device.state == "device");
    if !authorized {
        return Err("目标设备当前未处于 ADB 已授权状态，请刷新设备列表后重试。".to_string());
    }
    let scrcpy = find_scrcpy().ok_or_else(|| "未找到 scrcpy。请安装官方 scrcpy，并将其加入 PATH，或设置 SCRCPY_PATH。".to_string())?;

    let mut children = manager.children.lock().map_err(|_| "scrcpy 进程管理器不可用。")?;
    if let Some(child) = children.get_mut(&serial) {
        if child.try_wait().map_err(|error| format!("检查 scrcpy 进程失败：{error}"))?.is_none() {
            return Ok("该设备的 scrcpy 投屏窗口已经运行。".to_string());
        }
    }
    children.remove(&serial);

    let title = format!("GamePilot - {serial}");
    let mut child = Command::new(scrcpy)
        .args(["--serial", &serial, "--window-title", &title])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("启动 scrcpy 失败：{error}"))?;
    std::thread::sleep(Duration::from_millis(700));
    if let Some(status) = child.try_wait().map_err(|error| format!("检查 scrcpy 启动状态失败：{error}"))? {
        return Err(format!("scrcpy 启动后立即退出（{status}）。请检查官方版本、系统图形环境和 ADB 连接。"));
    }
    children.insert(serial.clone(), child);
    Ok(format!("已为设备 {serial} 启动 scrcpy 投屏窗口。"))
}

#[tauri::command]
fn stop_scrcpy(serial: String, manager: State<'_, ScrcpyProcessManager>) -> Result<String, String> {
    validate_device_serial(&serial)?;
    let mut children = manager.children.lock().map_err(|_| "scrcpy 进程管理器不可用。")?;
    if let Some(mut child) = children.remove(&serial) {
        let _ = child.kill();
        let _ = child.wait();
        Ok(format!("已停止设备 {serial} 的 scrcpy 投屏。"))
    } else {
        Ok("该设备当前没有由 GamePilot 启动的 scrcpy 进程。".to_string())
    }
}

fn parse_devices(output: &str) -> Vec<AdbDevice> {
    output.lines().skip_while(|line| !line.starts_with("List of devices")).skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let serial = fields.next()?.to_string();
            let state = fields.next()?.to_string();
            if serial.is_empty() { return None; }
            let mut model = None;
            let mut product = None;
            let mut device = None;
            let mut transport_id = None;
            for field in fields {
                if let Some((key, value)) = field.split_once(':') {
                    match key {
                        "model" => model = Some(value.replace('_', " ")),
                        "product" => product = Some(value.to_string()),
                        "device" => device = Some(value.to_string()),
                        "transport_id" => transport_id = Some(value.to_string()),
                        _ => {}
                    }
                }
            }
            Some(AdbDevice { serial, state, model, product, device, transport_id })
        })
        .collect()
}

#[tauri::command]
fn get_adb_snapshot() -> AdbSnapshot {
    let Some(adb) = find_adb() else {
        return AdbSnapshot {
            available: false,
            adb_path: None,
            version: None,
            devices: vec![],
            error: Some("未找到 ADB。请安装 Android SDK Platform-Tools，或将 adb 所在目录加入 PATH。".to_string()),
        };
    };

    let version = match run_adb(&adb, &["version"]) {
        Ok(value) => value.lines().next().map(str::to_string),
        Err(error) => return AdbSnapshot {
            available: false, adb_path: Some(adb.display().to_string()), version: None,
            devices: vec![], error: Some(error),
        },
    };

    match run_adb(&adb, &["devices", "-l"]) {
        Ok(output) => AdbSnapshot {
            available: true,
            adb_path: Some(adb.display().to_string()),
            version,
            devices: parse_devices(&output),
            error: None,
        },
        Err(error) => AdbSnapshot {
            available: false,
            adb_path: Some(adb.display().to_string()),
            version,
            devices: vec![],
            error: Some(error),
        },
    }
}


fn validate_adb_endpoint(value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 255 || value.chars().any(char::is_whitespace) || value.contains("://") {
        return Err("地址格式无效，请填写主机名或 IP:端口。".to_string());
    }
    let (host, port, is_ipv6) = if let Some(rest) = value.strip_prefix('[') {
        let (ipv6, suffix) = rest.split_once(']').ok_or("IPv6 地址缺少右方括号。")?;
        let port = suffix.strip_prefix(':').ok_or("地址必须包含端口。")?;
        if ipv6.parse::<std::net::Ipv6Addr>().is_err() {
            return Err("IPv6 地址格式无效。".to_string());
        }
        (ipv6, port, true)
    } else {
        let (host, port) = value.split_once(':').ok_or("地址必须采用 主机:端口 格式。")?;
        (host, port, false)
    };
    if host.is_empty() || host.len() > 200 || (!is_ipv6 && !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')) {
        return Err("主机名格式无效。IPv6 请使用 [地址]:端口 格式。".to_string());
    }
    let port_number = port.parse::<u16>().map_err(|_| "端口必须是 1 到 65535 之间的数字。")?;
    if port_number == 0 { return Err("端口不能为 0。".to_string()); }
    Ok(())
}

fn validate_device_serial(serial: &str) -> Result<(), String> {
    if serial.is_empty() || serial.len() > 255 || serial.starts_with('-')
        || !serial.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-' | '[' | ']')) {
        return Err("设备序列号格式无效。".to_string());
    }
    Ok(())
}

fn validate_apk_extension(path: &Path) -> Result<(), String> {
    if path.extension().and_then(|value| value.to_str()).map(|value| value.eq_ignore_ascii_case("apk")).unwrap_or(false) {
        Ok(())
    } else {
        Err("请选择 .apk 格式的安装文件。".to_string())
    }
}

fn output_value(output: Result<String, String>) -> Option<String> {
    output.ok().map(|value| value.trim().to_string()).filter(|value| !value.is_empty())
}

#[tauri::command]
fn install_target_game(serial: String, apk_path: String) -> Result<String, String> {
    validate_device_serial(&serial)?;
    let path = PathBuf::from(&apk_path);
    validate_apk_extension(&path)?;
    if !path.is_file() {
        return Err("APK 文件不存在或不是普通文件。".to_string());
    }
    let adb = adb_executable()?;
    let path_arg = path.to_str().ok_or("APK 路径不是有效的 UTF-8 路径。")?;
    let output = run_adb_with_timeout(&adb, &["-s", &serial, "install", "-r", path_arg], Duration::from_secs(180))?;
    let message = output.trim();
    if let Some(failure) = message.lines().find(|line| line.trim_start().starts_with("Failure")) {
        return Err(failure.trim().to_string());
    }
    if message.lines().any(|line| line.trim() == "Success") {
        Ok("APK 安装成功。".to_string())
    } else {
        Ok(if message.is_empty() { "ADB 安装命令已完成，请检查设备应用列表。".to_string() } else { message.to_string() })
    }
}

#[tauri::command]
fn launch_target_game(serial: String) -> Result<String, String> {
    validate_device_serial(&serial)?;
    let adb = adb_executable()?;
    let output = run_adb(&adb, &["-s", &serial, "shell", "monkey", "-p", TARGET_GAME_PACKAGE, "1"])?;
    let message = output.trim();
    Ok(if message.is_empty() { "已发送启动《我的养老时光》指令。".to_string() } else { message.to_string() })
}


#[tauri::command]
fn uninstall_target_game(serial: String) -> Result<String, String> {
    validate_device_serial(&serial)?;
    let adb = adb_executable()?;
    let output = run_adb_with_timeout(
        &adb,
        &["-s", &serial, "shell", "pm", "uninstall", TARGET_GAME_PACKAGE],
        Duration::from_secs(60),
    )?;
    let message = output.trim();
    if message.lines().any(|line| line.trim() == "Success") {
        Ok("《我的养老时光》已卸载。".to_string())
    } else {
        Err(if message.is_empty() {
            "卸载命令未返回成功状态，请检查设备。".to_string()
        } else {
            message.to_string()
        })
    }
}

fn is_target_game_installed(output: &str) -> bool {
    output.lines().any(|line| line.trim() == format!("package:{}", TARGET_GAME_PACKAGE))
}

#[tauri::command]
fn get_adb_device_details(serial: String) -> Result<AdbDeviceDetails, String> {
    validate_device_serial(&serial)?;
    let adb = adb_executable()?;
    let model = output_value(run_adb(&adb, &["-s", &serial, "shell", "getprop", "ro.product.model"]));
    let android_version = output_value(run_adb(&adb, &["-s", &serial, "shell", "getprop", "ro.build.version.release"]));
    let size_output = output_value(run_adb(&adb, &["-s", &serial, "shell", "wm", "size"]));
    let screen_resolution = size_output.and_then(|value| value.lines().last().map(|line| line.trim().replace("Physical size: ", "").replace("Override size: ", "")));
    let activity_output = output_value(run_adb(&adb, &["-s", &serial, "shell", "dumpsys", "activity", "activities"]));
    let foreground_activity = activity_output.and_then(|value| value.lines()
        .find(|line| line.contains("mResumedActivity") || line.contains("topResumedActivity"))
        .map(|line| line.trim().to_string()));
    let package_list = run_adb(&adb, &["-s", &serial, "shell", "pm", "list", "packages", TARGET_GAME_PACKAGE])?;
    let game_installed = is_target_game_installed(&package_list);
    let game_apk_path = if game_installed {
        let package_output = run_adb(&adb, &["-s", &serial, "shell", "pm", "path", TARGET_GAME_PACKAGE])?;
        package_output.lines()
            .find_map(|line| line.trim().strip_prefix("package:").map(str::to_string))
    } else {
        None
    };
    Ok(AdbDeviceDetails { serial, model, android_version, screen_resolution, foreground_activity, game_installed, game_apk_path })
}

fn adb_executable() -> Result<PathBuf, String> {
    find_adb().ok_or_else(|| "未找到 ADB。请安装 Android SDK Platform-Tools，并将 adb 加入 PATH。".to_string())
}

#[tauri::command]
fn adb_pair(address: String, pairing_code: String) -> Result<String, String> {
    validate_adb_endpoint(&address)?;
    if pairing_code.len() < 4 || pairing_code.len() > 12 || !pairing_code.chars().all(|c| c.is_ascii_digit()) {
        return Err("配对码应为 4 到 12 位数字。".to_string());
    }
    let adb = adb_executable()?;
    let result = run_adb(&adb, &["pair", &address, &pairing_code]);
    result.map(|output| {
        let text = output.trim();
        if text.is_empty() { "ADB 配对命令已完成，请检查手机上的配对状态。".to_string() } else { text.to_string() }
    }).map_err(|error| error.replace(&pairing_code, "[已隐藏]"))
}

#[tauri::command]
fn adb_connect(address: String) -> Result<String, String> {
    validate_adb_endpoint(&address)?;
    let adb = adb_executable()?;
    run_adb(&adb, &["connect", &address]).map(|output| {
        let text = output.trim();
        if text.is_empty() { "ADB connect 命令已完成。".to_string() } else { text.to_string() }
    })
}

#[tauri::command]
fn adb_disconnect(address: String) -> Result<String, String> {
    validate_adb_endpoint(&address)?;
    let adb = adb_executable()?;
    run_adb(&adb, &["disconnect", &address]).map(|output| {
        let text = output.trim();
        if text.is_empty() { "ADB disconnect 命令已完成。".to_string() } else { text.to_string() }
    })
}


#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    fn test_site_integration(origin: &str) -> super::integration_registry::SiteIntegration {
        super::integration_registry::SiteIntegration {
            id: "a".repeat(64),
            origin: origin.to_string(),
            exchange_endpoint: "https://api.example.net/gamepilot/exchange".to_string(),
            session_bootstrap_endpoint: format!("{origin}/gamepilot/bootstrap"),
            created_at: 1,
            updated_at: 1,
            version: 1,
        }
    }

    fn resolve_test_integration(origin: &str) -> Option<super::integration_registry::SiteIntegration> {
        Some(test_site_integration(origin))
    }

    use super::{browser_profile_id, browser_window_label, inspect_browser_oauth_navigation, is_target_game_installed, parse_browser_url, parse_external_url, redirect_target_matches, safe_download_filename, single_query_value, validate_adb_endpoint, TARGET_GAME_PACKAGE};

    #[test]
    fn popup_request_is_one_shot_and_bound_to_its_source_window() {
        let origin = "https://popup-source.example.test";
        let label = super::browser_window_label(&super::browser_profile_id(origin));
        let mut pending = HashMap::new();
        pending.insert("request-1".to_string(), super::PendingBrowserPopup {
            source_label: label.clone(),
            origin: origin.to_string(),
            target: url::Url::parse("https://identity.example.test/authorize?code=secret").unwrap(),
            created_at: std::time::Instant::now(),
        });

        let accepted = super::take_pending_browser_popup(&mut pending, &label, "request-1").unwrap();
        assert_eq!(accepted.target.host_str(), Some("identity.example.test"));
        assert!(super::take_pending_browser_popup(&mut pending, &label, "request-1").is_none());
    }

    #[test]
    fn popup_request_rejects_wrong_source_and_consumes_the_handle() {
        let origin = "https://popup-owner.example.test";
        let label = super::browser_window_label(&super::browser_profile_id(origin));
        let other_label = super::browser_window_label(&super::browser_profile_id("https://other.example.test"));
        let mut pending = HashMap::new();
        pending.insert("request-2".to_string(), super::PendingBrowserPopup {
            source_label: label.clone(),
            origin: origin.to_string(),
            target: url::Url::parse("https://identity.example.test/authorize").unwrap(),
            created_at: std::time::Instant::now(),
        });

        assert!(super::take_pending_browser_popup(&mut pending, &other_label, "request-2").is_none());
        assert!(super::take_pending_browser_popup(&mut pending, &label, "request-2").is_none());
    }

    #[test]
    fn popup_request_rejects_expired_handles() {
        let origin = "https://popup-expired.example.test";
        let label = super::browser_window_label(&super::browser_profile_id(origin));
        let mut pending = HashMap::new();
        pending.insert("request-3".to_string(), super::PendingBrowserPopup {
            source_label: label.clone(),
            origin: origin.to_string(),
            target: url::Url::parse("https://identity.example.test/authorize").unwrap(),
            created_at: std::time::Instant::now() - std::time::Duration::from_secs(61),
        });

        assert!(super::take_pending_browser_popup(&mut pending, &label, "request-3").is_none());
        assert!(!pending.contains_key("request-3"));
    }

    #[test]
    fn browser_accepts_only_http_and_https_urls() {
        assert_eq!(parse_browser_url("https://example.com/path").unwrap().scheme(), "https");
        assert_eq!(parse_browser_url("http://localhost:3000").unwrap().host_str(), Some("localhost"));
        assert!(parse_browser_url("javascript:alert(1)").is_err());
        assert!(parse_browser_url("file:///etc/passwd").is_err());
        assert!(parse_browser_url("data:text/html,hello").is_err());
    }

    #[test]
    fn browser_page_event_urls_never_expose_oauth_or_credential_parameters() {
        let url = url::Url::parse(
            "https://user:password@example.test/callback?keep=1&code=secret-code&state=secret-state&access_token=secret-token&handoff=secret-handoff&client_secret=secret-value#fragment"
        ).unwrap();
        assert_eq!(
            super::sanitize_browser_event_url(&url),
            "https://example.test/callback?keep=1"
        );
    }

    #[test]
    fn browser_profiles_are_stable_and_origin_scoped() {
        let first = browser_profile_id("https://example.com");
        let same = browser_profile_id("https://example.com");
        let other = browser_profile_id("https://example.org");
        assert_eq!(first, same);
        assert_ne!(first, other);
        assert!(browser_window_label(&first).starts_with("gamepilot-web-"));
        assert_ne!(browser_window_label(&first), browser_window_label(&other));
    }

    #[test]
    fn browser_download_names_are_safe_and_nonempty() {
        assert_eq!(safe_download_filename(&url::Url::parse("https://example.com/files/report-2026.pdf").unwrap()), "report-2026.pdf");
        assert_eq!(safe_download_filename(&url::Url::parse("https://example.com/").unwrap()), "download.bin");
    }

    #[test]
    fn external_url_policy_allows_only_explicit_os_schemes() {
        assert!(parse_external_url("mailto:user@example.com").is_ok());
        assert!(parse_external_url("tel:+123456789").is_ok());
        assert!(parse_external_url("weixin://dl/business").is_ok());
        assert!(parse_external_url("javascript:alert(1)").is_err());
        assert!(parse_external_url("file:///etc/passwd").is_err());
        assert!(parse_external_url("customapp://run").is_err());
    }

    #[test]
    fn validates_device_serials_without_shell_metacharacters() {
        assert!(super::validate_device_serial("192.168.1.20:5555").is_ok());
        assert!(super::validate_device_serial("R58M123ABC").is_ok());
        assert!(super::validate_device_serial("-s").is_err());
        assert!(super::validate_device_serial("device;whoami").is_err());
        assert!(super::validate_device_serial("device name").is_err());
    }

    #[test]
    fn target_game_package_is_fixed() {
        assert_eq!(TARGET_GAME_PACKAGE, "com.myretirementtime.wdylsg");
    }

    #[test]
    fn detects_only_exact_target_game_package() {
        assert!(is_target_game_installed("package:com.myretirementtime.wdylsg\n"));
        assert!(!is_target_game_installed(""));
        assert!(!is_target_game_installed("package:com.myretirementtime.wdylsg.debug\n"));
        assert!(!is_target_game_installed("package:com.other.game\n"));
    }

    #[test]
    fn accepts_only_apk_file_extensions() {
        assert!(super::validate_apk_extension(std::path::Path::new("/tmp/game.apk")).is_ok());
        assert!(super::validate_apk_extension(std::path::Path::new("/tmp/game.APK")).is_ok());
        assert!(super::validate_apk_extension(std::path::Path::new("/tmp/game.zip")).is_err());
        assert!(super::validate_apk_extension(std::path::Path::new("/tmp/game")).is_err());
    }

    #[test]
    fn accepts_ipv4_and_hostname_endpoints() {
        assert!(validate_adb_endpoint("192.168.1.20:37123").is_ok());
        assert!(validate_adb_endpoint("android-device.local:5555").is_ok());
    }

    #[test]
    fn accepts_bracketed_ipv6_endpoint() {
        assert!(validate_adb_endpoint("[2001:db8::1]:5555").is_ok());
    }

    #[test]
    fn rejects_missing_or_invalid_ports() {
        assert!(validate_adb_endpoint("192.168.1.20").is_err());
        assert!(validate_adb_endpoint("192.168.1.20:0").is_err());
        assert!(validate_adb_endpoint("192.168.1.20:abc").is_err());
    }

    #[test]
    fn rejects_shell_like_or_url_input() {
        assert!(validate_adb_endpoint("host:5555;whoami").is_err());
        assert!(validate_adb_endpoint("tcp://host:5555").is_err());
        assert!(validate_adb_endpoint("host name:5555").is_err());
    }

    #[test]
    fn rejects_unbracketed_ipv6() {
        assert!(validate_adb_endpoint("2001:db8::1:5555").is_err());
    }
    #[test]
    fn captures_and_validates_website_owned_oauth_callback_without_exposing_code() {
        let label = super::browser_window_label(&super::browser_profile_id("https://callback-capture.example.test"));
        let authorization = url::Url::parse(
            "https://identity.example.test/authorize?client_id=client-a&response_type=code&redirect_uri=https%3A%2F%2Fcallback-capture.example.test%2Fcallback%3Ftenant%3D1&state=state-123"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &authorization, resolve_test_integration), Some("authorization_started"));

        let callback = url::Url::parse(
            "https://callback-capture.example.test/callback?tenant=1&state=state-123&code=one-time-code"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &callback, resolve_test_integration), Some("validated"));
        assert_eq!(inspect_browser_oauth_navigation(&label, &callback, resolve_test_integration), None);
    }

    #[test]
    fn rejects_oauth_state_mismatch_and_consumes_the_attempt() {
        let label = super::browser_window_label(&super::browser_profile_id("https://state-mismatch.example.test"));
        let authorization = url::Url::parse(
            "https://identity.example.test/authorize?response_type=code&redirect_uri=https%3A%2F%2Fstate-mismatch.example.test%2Fcallback&state=expected-state"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &authorization, resolve_test_integration), Some("authorization_started"));

        let callback = url::Url::parse(
            "https://state-mismatch.example.test/callback?state=attacker-state&code=one-time-code"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &callback, resolve_test_integration), Some("state_mismatch"));
        assert_eq!(inspect_browser_oauth_navigation(&label, &callback, resolve_test_integration), None);
    }

    #[test]
    fn handoff_ticket_stays_native_and_can_be_taken_only_once() {
        let label = super::browser_window_label(&super::browser_profile_id("https://native-ticket.example.test"));
        let authorization = url::Url::parse(
            "https://identity.example.test/authorize?response_type=code&redirect_uri=https%3A%2F%2Fnative-ticket.example.test%2Fcallback&state=native-ticket-state"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &authorization, resolve_test_integration), Some("authorization_started"));

        let handoff = url::Url::parse(
            "gamepilot://oauth/return?state=native-ticket-state&handoff=0123456789abcdef0123456789abcdef"
        ).unwrap();
        assert_eq!(super::consume_gamepilot_oauth_handoff(&handoff, resolve_test_integration), Some((label.clone(), "handoff_received")));

        let mut pending = super::pending_browser_oauth().lock().unwrap();
        let redemption = super::take_pending_handoff_redemption(&mut pending, &label, resolve_test_integration).unwrap();
        assert_eq!(redemption.ticket, "0123456789abcdef0123456789abcdef");
        assert_eq!(redemption.integration_id, "a".repeat(64));
        assert_eq!(redemption.origin, "https://native-ticket.example.test");
        assert!(super::take_pending_handoff_redemption(&mut pending, &label, resolve_test_integration).is_none());
    }

    #[test]
    fn accepts_only_state_bound_opaque_deep_link_handoff() {
        let label = super::browser_window_label(&super::browser_profile_id("https://deep-link-accepted.example.test"));
        let authorization = url::Url::parse(
            "https://identity.example.test/authorize?response_type=code&redirect_uri=https%3A%2F%2Fdeep-link-accepted.example.test%2Fcallback&state=deep-link-state"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &authorization, resolve_test_integration), Some("authorization_started"));

        let callback = url::Url::parse(
            "https://deep-link-accepted.example.test/callback?state=deep-link-state&code=one-time-code"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &callback, resolve_test_integration), Some("validated"));

        let callback = url::Url::parse(
            "gamepilot://oauth/return?state=deep-link-state&handoff=0123456789abcdef0123456789abcdef"
        ).unwrap();
        assert_eq!(super::consume_gamepilot_oauth_handoff(&callback, resolve_test_integration), Some((label.to_string(), "handoff_received")));
        assert_eq!(super::consume_gamepilot_oauth_handoff(&callback, resolve_test_integration), None);
    }

    #[test]
    fn accepts_handoff_when_authorization_callback_runs_in_external_client() {
        let label = super::browser_window_label(&super::browser_profile_id("https://external-client.example.test"));
        let authorization = url::Url::parse(
            "https://identity.example.test/authorize?response_type=code&redirect_uri=https%3A%2F%2Fexternal-client.example.test%2Fcallback&state=external-client-state"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &authorization, resolve_test_integration), Some("authorization_started"));

        let handoff = url::Url::parse(
            "gamepilot://oauth/return?state=external-client-state&handoff=0123456789abcdef0123456789abcdef"
        ).unwrap();
        assert_eq!(
            super::consume_gamepilot_oauth_handoff(&handoff, resolve_test_integration),
            Some((label, "handoff_received"))
        );
    }

    #[test]
    fn accepts_only_base64url_opaque_handoff_ticket_characters() {
        assert!(super::is_opaque_handoff_ticket("0123456789abcdef0123456789abcdef"));
        assert!(super::is_opaque_handoff_ticket("A_-".repeat(11).as_str()));
        for ticket in [
            "short",
            "0123456789abcdef0123456789abcde/",
            "0123456789abcdef0123456789abcde+",
            "0123456789abcdef0123456789abcde=",
            "0123456789abcdef0123456789abcde%2F",
            "0123456789abcdef0123456789abcde ",
        ] {
            assert!(!super::is_opaque_handoff_ticket(ticket), "{ticket}");
        }
    }

    #[test]
    fn rejects_deep_link_authorization_codes_duplicate_parameters_and_wrong_targets() {
        let label = super::browser_window_label(&super::browser_profile_id("https://deep-link-reject.example.test"));
        let authorization = url::Url::parse(
            "https://identity.example.test/authorize?response_type=code&redirect_uri=https%3A%2F%2Fdeep-link-reject.example.test%2Fcallback&state=deep-link-reject-state"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &authorization, resolve_test_integration), Some("authorization_started"));

        let code_callback = url::Url::parse(
            "gamepilot://oauth/return?state=deep-link-reject-state&handoff=0123456789abcdef0123456789abcdef&code=must-not-accept"
        ).unwrap();
        assert_eq!(super::consume_gamepilot_oauth_handoff(&code_callback, resolve_test_integration), None);

        let duplicate_state = url::Url::parse(
            "gamepilot://oauth/return?state=deep-link-reject-state&state=other&handoff=0123456789abcdef0123456789abcdef"
        ).unwrap();
        assert_eq!(super::consume_gamepilot_oauth_handoff(&duplicate_state, resolve_test_integration), None);

        let wrong_target = url::Url::parse(
            "gamepilot://other/return?state=deep-link-reject-state&handoff=0123456789abcdef0123456789abcdef"
        ).unwrap();
        assert_eq!(super::consume_gamepilot_oauth_handoff(&wrong_target, resolve_test_integration), None);
    }

    #[test]
    fn rejects_oauth_start_from_a_webview_profile_for_another_origin() {
        let wrong_profile = super::browser_window_label(&super::browser_profile_id("https://other.example.test"));
        let authorization = url::Url::parse(
            "https://identity.example.test/authorize?response_type=code&redirect_uri=https%3A%2F%2Fapp.example.test%2Fcallback&state=wrong-profile-state"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&wrong_profile, &authorization, resolve_test_integration), None);
    }

    #[test]
    fn invalidates_pending_oauth_when_integration_version_changes() {
        let label = super::browser_window_label(&super::browser_profile_id("https://version-change.example.test"));
        let authorization = url::Url::parse(
            "https://identity.example.test/authorize?response_type=code&redirect_uri=https%3A%2F%2Fversion-change.example.test%2Fcallback&state=version-bound-state"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &authorization, resolve_test_integration), Some("authorization_started"));

        let callback = url::Url::parse(
            "https://version-change.example.test/callback?state=version-bound-state&code=one-time-code"
        ).unwrap();
        let changed_version = |origin: &str| {
            let mut integration = test_site_integration(origin);
            integration.version = 2;
            Some(integration)
        };
        assert_eq!(inspect_browser_oauth_navigation(&label, &callback, changed_version), Some("integration_changed"));
        assert_eq!(inspect_browser_oauth_navigation(&label, &callback, resolve_test_integration), None);
    }

    #[test]
    fn invalidates_pending_oauth_when_integration_is_deleted() {
        let label = super::browser_window_label(&super::browser_profile_id("https://deleted-site.example.test"));
        let authorization = url::Url::parse(
            "https://identity.example.test/authorize?response_type=code&redirect_uri=https%3A%2F%2Fdeleted-site.example.test%2Fcallback&state=deleted-integration-state"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &authorization, resolve_test_integration), Some("authorization_started"));

        let callback = url::Url::parse(
            "https://deleted-site.example.test/callback?state=deleted-integration-state&code=one-time-code"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &callback, |_| None), Some("integration_changed"));
    }

    #[test]
    fn deep_link_revalidates_integration_version_before_handoff_acceptance() {
        let label = super::browser_window_label(&super::browser_profile_id("https://deep-link-version.example.test"));
        let authorization = url::Url::parse(
            "https://identity.example.test/authorize?response_type=code&redirect_uri=https%3A%2F%2Fdeep-link-version.example.test%2Fcallback&state=deep-link-version-state"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &authorization, resolve_test_integration), Some("authorization_started"));

        let callback = url::Url::parse(
            "https://deep-link-version.example.test/callback?state=deep-link-version-state&code=one-time-code"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &callback, resolve_test_integration), Some("validated"));

        let handoff = url::Url::parse(
            "gamepilot://oauth/return?state=deep-link-version-state&handoff=0123456789abcdef0123456789abcdef"
        ).unwrap();
        let changed_version = |origin: &str| {
            let mut integration = test_site_integration(origin);
            integration.version = 2;
            Some(integration)
        };
        assert_eq!(
            super::consume_gamepilot_oauth_handoff(&handoff, changed_version),
            Some((label, "integration_changed"))
        );
    }

    #[test]
    fn rejects_oauth_redirect_mismatch_and_duplicate_security_parameters() {
        let expected = url::Url::parse("https://app.example.test/callback?tenant=1").unwrap();
        let wrong_origin = url::Url::parse("https://evil.example.test/callback?tenant=1&state=x&code=y").unwrap();
        let wrong_tenant = url::Url::parse("https://app.example.test/callback?tenant=2&state=x&code=y").unwrap();
        assert!(!redirect_target_matches(&expected, &wrong_origin));
        assert!(!redirect_target_matches(&expected, &wrong_tenant));

        let duplicate_state = url::Url::parse("https://identity.example.test/authorize?state=a&state=b").unwrap();
        assert_eq!(single_query_value(&duplicate_state, "state"), None);
    }


    #[test]
    fn rejects_deep_link_without_pending_state_or_with_unknown_parameters() {
        let no_pending = url::Url::parse(
            "gamepilot://oauth/return?state=no-pending-state&handoff=0123456789abcdef0123456789abcdef"
        ).unwrap();
        assert_eq!(super::consume_gamepilot_oauth_handoff(&no_pending, resolve_test_integration), None);

        let label = super::browser_window_label(&super::browser_profile_id("https://deep-link-no-pending.example.test"));
        let authorization = url::Url::parse(
            "https://identity.example.test/authorize?response_type=code&redirect_uri=https%3A%2F%2Fdeep-link-no-pending.example.test%2Fcallback&state=unknown-query-state"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &authorization, resolve_test_integration), Some("authorization_started"));

        let unknown = url::Url::parse(
            "gamepilot://oauth/return?state=unknown-query-state&handoff=0123456789abcdef0123456789abcdef&extra=1"
        ).unwrap();
        assert_eq!(super::consume_gamepilot_oauth_handoff(&unknown, resolve_test_integration), None);

        let duplicate_handoff = url::Url::parse(
            "gamepilot://oauth/return?state=unknown-query-state&handoff=0123456789abcdef0123456789abcdef&handoff=abcdef0123456789abcdef0123456789"
        ).unwrap();
        assert_eq!(super::consume_gamepilot_oauth_handoff(&duplicate_handoff, resolve_test_integration), None);
        super::clear_browser_oauth(&label);
    }

    #[test]
    fn rejects_deep_link_empty_oversized_ticket_and_fragment() {
        let label = super::browser_window_label(&super::browser_profile_id("https://deep-link-ticket-bounds.example.test"));
        let authorization = url::Url::parse(
            "https://identity.example.test/authorize?response_type=code&redirect_uri=https%3A%2F%2Fdeep-link-ticket-bounds.example.test%2Fcallback&state=ticket-bounds-state"
        ).unwrap();
        assert_eq!(inspect_browser_oauth_navigation(&label, &authorization, resolve_test_integration), Some("authorization_started"));

        let empty_ticket = url::Url::parse(
            "gamepilot://oauth/return?state=ticket-bounds-state&handoff="
        ).unwrap();
        assert_eq!(super::consume_gamepilot_oauth_handoff(&empty_ticket, resolve_test_integration), None);

        let long_ticket = format!(
            "gamepilot://oauth/return?state=ticket-bounds-state&handoff={}",
            "a".repeat(2049)
        );
        assert_eq!(super::consume_gamepilot_oauth_handoff(&url::Url::parse(&long_ticket).unwrap(), resolve_test_integration), None);

        let fragment = url::Url::parse(
            "gamepilot://oauth/return?state=ticket-bounds-state&handoff=0123456789abcdef0123456789abcdef#fragment"
        ).unwrap();
        assert_eq!(super::consume_gamepilot_oauth_handoff(&fragment, resolve_test_integration), None);
        super::clear_browser_oauth(&label);
    }

    #[test]
    fn expired_deep_link_attempt_is_consumed_and_reported() {
        // Use a private test map rather than the process-global pending registry:
        // other parallel tests may legitimately prune expired global transactions.
        let origin = "https://deep-link-expired.example.test";
        let label = super::browser_window_label(&super::browser_profile_id(origin));
        let mut pending = HashMap::new();
        pending.insert(label.to_string(), super::PendingBrowserOAuth {
            state: "expired-deep-link-state".to_string(),
            redirect_uri: url::Url::parse("https://deep-link-expired.example.test/callback").unwrap(),
            integration_id: "a".repeat(64),
            integration_version: 1,
            integration_origin: origin.to_string(),
            exchange_endpoint: "https://api.example.net/gamepilot/exchange".to_string(),
            session_bootstrap_endpoint: "https://deep-link-expired.example.test/gamepilot/bootstrap".to_string(),
            profile_id: super::browser_profile_id(origin),
            callback_seen: false,
            handoff_ticket: None,
            handoff_received_at: None,
            created_at: std::time::Instant::now() - std::time::Duration::from_secs(601),
        });

        assert_eq!(
            super::consume_pending_handoff(&mut pending, "expired-deep-link-state", &"A".repeat(32), resolve_test_integration),
            Some((label.to_string(), "expired"))
        );
        assert_eq!(
            super::consume_pending_handoff(&mut pending, "expired-deep-link-state", &"A".repeat(32), resolve_test_integration),
            None
        );
    }

}

fn main() {
    let builder = tauri::Builder::default();

    // The single-instance plugin must be registered before deep-link handling.
    // Windows/Linux forward the deep-link command-line argument to this callback.
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
        for argument in argv.iter() {
            handle_gamepilot_deep_link(app, argument);
        }
    }));

    builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(ScrcpyProcessManager::default())
        .setup(|app| {
            let app_handle = app.handle().clone();
            if let Some(urls) = app.deep_link().get_current()? {
                for url in urls {
                    handle_gamepilot_deep_link(&app_handle, url.as_str());
                }
            }

            let app_handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                for url in event.urls() {
                    handle_gamepilot_deep_link(&app_handle, url.as_str());
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![get_adb_snapshot, get_scrcpy_status, start_scrcpy, stop_scrcpy, adb_pair, adb_connect, adb_disconnect, get_adb_device_details, launch_target_game, install_target_game, uninstall_target_game, open_browser_url, open_browser_popup_request, open_external_url, browser_back, browser_forward, browser_reload, clear_browser_profile, clear_all_browser_profiles, close_browser_window, integration_registry::list_site_integrations, integration_registry::save_site_integration, integration_registry::delete_site_integration])
        .run(tauri::generate_context!())
        .expect("error while running GamePilot");
}
