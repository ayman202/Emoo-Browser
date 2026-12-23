#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use futures_util::StreamExt;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::webview::{DownloadEvent, PageLoadEvent, WebviewBuilder};
use tauri::window::WindowBuilder;
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl, WindowEvent,
};
use tokio::io::AsyncWriteExt;

const TOOLBAR_HEIGHT: f64 = 88.0;

const BLOCKED_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adnxs.com",
    "taboola.com",
    "outbrain.com",
    "criteo.com",
    "google-analytics.com",
    "googletagmanager.com",
    "connect.facebook.net",
    "hotjar.com",
    "clarity.ms",
    "mixpanel.com",
    "scorecardresearch.com",
    "amazon-adsystem.com",
    "popads.net",
    "mgid.com",
];

const TRACKING_PARAMS: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "fbclid",
    "gclid",
    "msclkid",
    "yclid",
    "mc_eid",
    "igshid",
];

const COSMETIC_SHIELD_JS: &str = r#"
(function(){
  try {
    if (document.getElementById('emoo-cosmetic-shield')) return;
    const s = document.createElement('style');
    s.id = 'emoo-cosmetic-shield';
    s.textContent = '.ad-banner,.ad-slot,.ad-container,.adsbygoogle,.sponsored-content,#popup-ad,.cookie-banner,[id^="google_ads_iframe"]{display:none !important;}';
    (document.head || document.documentElement).appendChild(s);
  } catch (_) {}
})();
"#;

#[derive(Default)]
struct BrowserState {
    next_id: u64,
    active_tab: Option<String>,
    /// tab_id -> true if showing an internal emoo:// page (toolbar fills 100%)
    tab_is_internal: HashMap<String, bool>,
    /// tab_id -> true if child webview has been created
    tab_has_webview: HashMap<String, bool>,
    blocked_total: u64,
    shield_enabled: bool,
}

struct SharedState(Mutex<BrowserState>);

#[derive(Serialize, Clone)]
struct TabUpdatePayload {
    tab_id: String,
    url: String,
    loading: bool,
    blocked_total: u64,
}

#[derive(Serialize, Clone)]
struct DownloadProgress {
    id: u64,
    filename: String,
    received_bytes: u64,
    total_bytes: Option<u64>,
    status: String,
    saved_path: Option<String>,
}

fn strip_tracking_params(url: &str) -> String {
    let Some((base, query)) = url.split_once('?') else {
        return url.to_owned();
    };
    let (q, frag) = match query.split_once('#') {
        Some((a, b)) => (a, Some(b)),
        None => (query, None),
    };
    let kept: Vec<&str> = q
        .split('&')
        .filter(|pair| {
            let key = pair.split('=').next().unwrap_or("").to_ascii_lowercase();
            !pair.is_empty() && !TRACKING_PARAMS.contains(&key.as_str())
        })
        .collect();
    let mut out = if kept.is_empty() {
        base.to_owned()
    } else {
        format!("{base}?{}", kept.join("&"))
    };
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

fn is_blocked_tracker(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    BLOCKED_DOMAINS.iter().any(|d| lower.contains(d))
}

fn sanitize_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("emoo-download.bin");
    let cleaned: String = base
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\0'))
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "emoo-download.bin".to_owned()
    } else {
        trimmed.chars().take(160).collect()
    }
}

fn layout_views(app: &AppHandle, logical_w: f64, logical_h: f64) {
    let w = logical_w.max(320.0);
    let h = logical_h.max(240.0);
    let (active_id, is_internal) = {
        let state = app.state::<SharedState>();
        let Ok(guard) = state.0.lock() else {
            return;
        };
        let active = guard.active_tab.clone();
        let internal = active
            .as_ref()
            .and_then(|id| guard.tab_is_internal.get(id).copied())
            .unwrap_or(true);
        (active, internal)
    };

    if let Some(toolbar) = app.get_webview("toolbar") {
        let tb_h = if is_internal { h } else { TOOLBAR_HEIGHT.min(h) };
        let _ = toolbar.set_position(LogicalPosition::new(0.0, 0.0));
        let _ = toolbar.set_size(LogicalSize::new(w, tb_h));
    }

    if let Some(active) = active_id {
        if !is_internal {
            if let Some(wv) = app.get_webview(&active) {
                let content_h = (h - TOOLBAR_HEIGHT).max(80.0);
                let _ = wv.set_position(LogicalPosition::new(0.0, TOOLBAR_HEIGHT));
                let _ = wv.set_size(LogicalSize::new(w, content_h));
            }
        }
    }
}

fn current_logical_size(app: &AppHandle) -> (f64, f64) {
    if let Some(win) = app.get_window("main") {
        let scale = win.scale_factor().unwrap_or(1.0);
        if let Ok(phys) = win.inner_size() {
            let log = phys.to_logical::<f64>(scale);
            return (log.width, log.height);
        }
    }
    (1280.0, 820.0)
}

fn hide_all_tab_webviews(app: &AppHandle) {
    let ids: Vec<String> = {
        let state = app.state::<SharedState>();
        let collected = match state.0.lock() {
            Ok(g) => g.tab_has_webview.keys().cloned().collect(),
            Err(_) => Vec::new(),
        };
        collected
    };
    for id in ids {
        if let Some(wv) = app.get_webview(&id) {
            let _ = wv.hide();
        }
    }
}

fn ensure_or_navigate_tab_webview(
    app: &AppHandle,
    tab_id: &str,
    raw_url: &str,
    is_private: bool,
) -> Result<String, String> {
    let cleaned = strip_tracking_params(raw_url);
    let parsed: tauri::Url = cleaned.parse().map_err(|_| "رابط غير صالح".to_owned())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("يُسمح فقط بروابط http و https.".to_owned());
    }

    let has_wv = {
        let state = app.state::<SharedState>();
        let g = state.0.lock().map_err(|_| "lock failed")?;
        g.tab_has_webview.get(tab_id).copied().unwrap_or(false)
    };

    if has_wv {
        if let Some(wv) = app.get_webview(tab_id) {
            let _ = wv.navigate(parsed.clone());
            return Ok(parsed.to_string());
        }
    }

    let win = app.get_window("main").ok_or("النافذة الرئيسية غير متاحة")?;
    let (w, h) = current_logical_size(app);
    let content_h = (h - TOOLBAR_HEIGHT).max(80.0);

    let shield_on = {
        let state = app.state::<SharedState>();
        let enabled = state.0.lock().map(|g| g.shield_enabled).unwrap_or(true);
        enabled
    };

    let app_for_nav = app.clone();
    let app_for_load = app.clone();
    let app_for_dl = app.clone();
    let tab_id_load = tab_id.to_owned();

    let mut builder = WebviewBuilder::new(tab_id, WebviewUrl::External(parsed.clone()))
        .incognito(is_private)
        .on_navigation(move |nav_url| {
            let state = app_for_nav.state::<SharedState>();
            let enabled = state.0.lock().map(|g| g.shield_enabled).unwrap_or(true);
            if enabled && is_blocked_tracker(nav_url.as_str()) {
                if let Ok(mut g) = state.0.lock() {
                    g.blocked_total += 1;
                }
                return false;
            }
            true
        })
        .on_page_load(move |_wv, payload| {
            let loading = matches!(payload.event(), PageLoadEvent::Started);
            let blocked_total = app_for_load
                .state::<SharedState>()
                .0
                .lock()
                .map(|g| g.blocked_total)
                .unwrap_or(0);
            let _ = app_for_load.emit(
                "emoo://tab-updated",
                TabUpdatePayload {
                    tab_id: tab_id_load.clone(),
                    url: payload.url().to_string(),
                    loading,
                    blocked_total,
                },
            );
        })
        .on_download(move |_wv, event| match event {
            DownloadEvent::Requested { url, destination } => {
                let raw_name = destination
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("emoo-download.bin");
                let safe_name = sanitize_filename(raw_name);
                if let Some(dir) = dirs::download_dir() {
                    *destination = dir.join(&safe_name);
                }
                let _ = app_for_dl.emit(
                    "emoo://download-progress",
                    DownloadProgress {
                        id: 0,
                        filename: safe_name,
                        received_bytes: 0,
                        total_bytes: None,
                        status: "downloading".to_owned(),
                        saved_path: Some(url.to_string()),
                    },
                );
                true
            }
            DownloadEvent::Finished { url, path, success } => {
                let fname = path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("emoo-download")
                    .to_owned();
                let _ = app_for_dl.emit(
                    "emoo://download-progress",
                    DownloadProgress {
                        id: 0,
                        filename: fname,
                        received_bytes: 0,
                        total_bytes: None,
                        status: if success { "completed" } else { "failed" }.to_owned(),
                        saved_path: path
                            .map(|p| p.to_string_lossy().to_string())
                            .or_else(|| Some(url.to_string())),
                    },
                );
                true
            }
            _ => true,
        });

    if shield_on {
        builder = builder.initialization_script(COSMETIC_SHIELD_JS);
    }

    win.add_child(
        builder,
        LogicalPosition::new(0.0, TOOLBAR_HEIGHT),
        LogicalSize::new(w, content_h),
    )
    .map_err(|e| e.to_string())?;

    let state = app.state::<SharedState>();
    if let Ok(mut g) = state.0.lock() {
        g.tab_has_webview.insert(tab_id.to_owned(), true);
    }
    Ok(parsed.to_string())
}

#[tauri::command]
fn navigate_tab(
    app: AppHandle,
    tab_id: String,
    url: String,
    is_private: bool,
    state: tauri::State<'_, SharedState>,
) -> Result<String, String> {
    let is_internal = url.starts_with("emoo://");
    {
        let mut g = state.0.lock().map_err(|_| "lock failed")?;
        g.active_tab = Some(tab_id.clone());
        g.tab_is_internal.insert(tab_id.clone(), is_internal);
    }

    let (w, h) = current_logical_size(&app);
    hide_all_tab_webviews(&app);

    if is_internal {
        layout_views(&app, w, h);
        return Ok(url);
    }

    let final_url = ensure_or_navigate_tab_webview(&app, &tab_id, &url, is_private)?;
    if let Some(wv) = app.get_webview(&tab_id) {
        let _ = wv.show();
    }
    layout_views(&app, w, h);
    Ok(final_url)
}

#[tauri::command]
fn activate_tab(
    app: AppHandle,
    tab_id: String,
    is_internal: bool,
    state: tauri::State<'_, SharedState>,
) -> Result<(), String> {
    {
        let mut g = state.0.lock().map_err(|_| "lock failed")?;
        g.active_tab = Some(tab_id.clone());
        g.tab_is_internal.insert(tab_id.clone(), is_internal);
    }
    let (w, h) = current_logical_size(&app);
    hide_all_tab_webviews(&app);
    if !is_internal {
        if let Some(wv) = app.get_webview(&tab_id) {
            let _ = wv.show();
        }
    }
    layout_views(&app, w, h);
    Ok(())
}

#[tauri::command]
fn close_tab_webview(
    app: AppHandle,
    tab_id: String,
    state: tauri::State<'_, SharedState>,
) -> Result<(), String> {
    {
        let mut g = state.0.lock().map_err(|_| "lock failed")?;
        g.tab_is_internal.remove(&tab_id);
        g.tab_has_webview.remove(&tab_id);
        if g.active_tab.as_deref() == Some(tab_id.as_str()) {
            g.active_tab = None;
        }
    }
    if let Some(wv) = app.get_webview(&tab_id) {
        let _ = wv.close();
    }
    Ok(())
}

#[tauri::command]
fn tab_action(app: AppHandle, tab_id: String, action: String) -> Result<(), String> {
    let Some(wv) = app.get_webview(&tab_id) else {
        return Ok(());
    };
    match action.as_str() {
        "back" => {
            let _ = wv.eval("window.history.back();");
        }
        "forward" => {
            let _ = wv.eval("window.history.forward();");
        }
        "reload" => {
            let _ = wv.eval("window.location.reload();");
        }
        _ => {}
    }
    Ok(())
}

#[tauri::command]
fn set_shield_enabled(enabled: bool, state: tauri::State<'_, SharedState>) -> Result<u64, String> {
    let mut g = state.0.lock().map_err(|_| "lock failed")?;
    g.shield_enabled = enabled;
    Ok(g.blocked_total)
}

#[tauri::command]
async fn start_unlimited_download(
    app: AppHandle,
    url: String,
    filename: Option<String>,
    state: tauri::State<'_, SharedState>,
) -> Result<u64, String> {
    let parsed: tauri::Url = url.parse().map_err(|_| "رابط التنزيل غير صالح".to_owned())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("يُسمح فقط بروابط http و https.".to_owned());
    }

    let raw_name = filename
        .filter(|s| !s.trim().is_empty())
        .or_else(|| parsed.path_segments().and_then(|s| s.last()).map(str::to_owned))
        .unwrap_or_else(|| "emoo-download.bin".to_owned());
    let safe_name = sanitize_filename(&raw_name);
    let target_path = dirs::download_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(&safe_name);

    let dl_id = {
        let mut g = state.0.lock().map_err(|_| "lock failed")?;
        g.next_id += 1;
        g.next_id
    };

    tokio::spawn(async move {
        let Ok(client) = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 EmooBrowser/1.2.0")
            .build()
        else {
            return;
        };

        let Ok(resp) = client.get(&url).send().await else {
            let _ = app.emit(
                "emoo://download-progress",
                DownloadProgress {
                    id: dl_id,
                    filename: safe_name,
                    received_bytes: 0,
                    total_bytes: None,
                    status: "failed".to_owned(),
                    saved_path: None,
                },
            );
            return;
        };

        let total_bytes = resp.content_length();
        let Ok(mut file) = tokio::fs::File::create(&target_path).await else {
            return;
        };

        let mut received: u64 = 0;
        let mut stream = resp.bytes_stream();
        let mut last_emit: u64 = 0;

        while let Some(Ok(chunk)) = stream.next().await {
            if file.write_all(&chunk).await.is_err() {
                let _ = app.emit(
                    "emoo://download-progress",
                    DownloadProgress {
                        id: dl_id,
                        filename: safe_name,
                        received_bytes: received,
                        total_bytes,
                        status: "failed".to_owned(),
                        saved_path: None,
                    },
                );
                return;
            }
            received += chunk.len() as u64;
            if received - last_emit >= 256 * 1024 {
                last_emit = received;
                let _ = app.emit(
                    "emoo://download-progress",
                    DownloadProgress {
                        id: dl_id,
                        filename: safe_name.clone(),
                        received_bytes: received,
                        total_bytes,
                        status: "downloading".to_owned(),
                        saved_path: None,
                    },
                );
            }
        }

        let _ = file.flush().await;
        let _ = app.emit(
            "emoo://download-progress",
            DownloadProgress {
                id: dl_id,
                filename: safe_name,
                received_bytes: received,
                total_bytes,
                status: "completed".to_owned(),
                saved_path: Some(target_path.to_string_lossy().to_string()),
            },
        );
    });

    Ok(dl_id)
}

fn main() {
    tauri::Builder::default()
        .manage(SharedState(Mutex::new(BrowserState {
            shield_enabled: true,
            ..Default::default()
        })))
        .setup(|app| {
            let main_win = WindowBuilder::new(app, "main")
                .title("Emoo Browser")
                .inner_size(1340.0, 840.0)
                .min_inner_size(820.0, 560.0)
                .center()
                .build()?;

            let scale = main_win.scale_factor().unwrap_or(1.0);
            let phys = main_win.inner_size()?;
            let logical = phys.to_logical::<f64>(scale);

            main_win.add_child(
                WebviewBuilder::new("toolbar", WebviewUrl::App("index.html".into())),
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(logical.width, logical.height),
            )?;

            let app_handle = app.handle().clone();
            let win_clone = main_win.clone();
            main_win.on_window_event(move |event| match event {
                WindowEvent::Resized(size) => {
                    let s = win_clone.scale_factor().unwrap_or(1.0);
                    let log = size.to_logical::<f64>(s);
                    layout_views(&app_handle, log.width, log.height);
                }
                WindowEvent::ScaleFactorChanged { new_inner_size, scale_factor, .. } => {
                    let log = new_inner_size.to_logical::<f64>(*scale_factor);
                    layout_views(&app_handle, log.width, log.height);
                }
                _ => {}
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            navigate_tab,
            activate_tab,
            close_tab_webview,
            tab_action,
            set_shield_enabled,
            start_unlimited_download
        ])
        .run(tauri::generate_context!())
        .expect("error while running Emoo Desktop Browser");
}
