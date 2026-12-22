#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use futures_util::StreamExt;
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, WebviewUrl, WebviewWindowBuilder};
use tokio::io::AsyncWriteExt;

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

struct AppState {
    next_id: Mutex<u64>,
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

/// فتح أي موقع (Facebook, Instagram, Gmail, X, WhatsApp, Cloudflare, Netflix, Spotify, WebRTC)
/// في نافذة WebView2 / WebKit أصلية كاملة.
#[tauri::command]
async fn open_native_site(
    app: AppHandle,
    url: String,
    title: Option<String>,
    private_mode: bool,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let cleaned = strip_tracking_params(&url);
    let parsed: tauri::Url = cleaned.parse().map_err(|_| "رابط غير صالح".to_owned())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("يُسمح فقط بروابط http و https.".to_owned());
    }

    let win_num = {
        let mut c = state.next_id.lock().map_err(|_| "lock failed")?;
        *c += 1;
        *c
    };
    let label = if private_mode {
        format!("private-{win_num}")
    } else {
        format!("site-{win_num}")
    };

    let host = parsed.host_str().unwrap_or("Site").to_owned();
    let win_title = title.unwrap_or_else(|| {
        if private_mode {
            format!("Emoo Private — {host}")
        } else {
            format!("Emoo — {host}")
        }
    });

    WebviewWindowBuilder::new(&app, &label, WebviewUrl::External(parsed))
        .title(win_title)
        .inner_size(1280.0, 820.0)
        .incognito(private_mode)
        .on_navigation(|nav_url| !is_blocked_tracker(nav_url.as_str()))
        .build()
        .map_err(|e| e.to_string())?;

    Ok(label)
}

/// تنزيل مباشر غير محدود الحجم (> 25 MB حتى عشرات الجيجابايت) إلى مجلد Downloads/.
#[tauri::command]
async fn start_unlimited_download(
    app: AppHandle,
    url: String,
    filename: Option<String>,
    state: tauri::State<'_, AppState>,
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
        let mut c = state.next_id.lock().map_err(|_| "lock failed")?;
        *c += 1;
        *c
    };

    tokio::spawn(async move {
        let Ok(client) = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 EmooBrowser/1.1.0")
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
        .manage(AppState {
            next_id: Mutex::new(0),
        })
        .invoke_handler(tauri::generate_handler![
            open_native_site,
            start_unlimited_download
        ])
        .run(tauri::generate_context!())
        .expect("error while running Emoo Desktop Browser");
}
