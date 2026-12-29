//! Media dragged into the window that the web page cannot read on its own.

use std::sync::Mutex;
use std::time::Duration;

use tauri::ipc::Response;
use tauri_plugin_http::reqwest;

const MAX_BYTES: u64 = 50 * 1024 * 1024;

/// Copies of the dragged temporary files, by name.
#[derive(Default)]
pub struct HeldFiles(Mutex<Vec<(String, Vec<u8>)>>);

#[cfg(target_os = "macos")]
fn dragged_paths() -> Vec<std::path::PathBuf> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardNameDrag, NSPasteboardTypeFileURL};
    use objc2_foundation::NSURL;

    let pasteboard = NSPasteboard::pasteboardWithName(unsafe { NSPasteboardNameDrag });
    let Some(items) = pasteboard.pasteboardItems() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| item.stringForType(unsafe { NSPasteboardTypeFileURL }))
        .filter_map(|url| NSURL::URLWithString(&url)?.path())
        .map(|path| path.to_string().into())
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn dragged_paths() -> Vec<std::path::PathBuf> {
    Vec::new()
}

/// Reads the files that are in the temporary folder. Others do not vanish after a drop.
fn read_temporary(paths: Vec<std::path::PathBuf>) -> Vec<(String, Vec<u8>)> {
    let Ok(temp_dir) = std::env::temp_dir().canonicalize() else {
        return Vec::new();
    };
    let mut left = MAX_BYTES;
    let mut files = Vec::new();
    for path in paths {
        let Ok(path) = path.canonicalize() else { continue };
        let Ok(metadata) = path.metadata() else { continue };
        if !path.starts_with(&temp_dir) || !metadata.is_file() || metadata.len() > left {
            continue;
        }
        if let (Some(name), Ok(data)) = (path.file_name(), std::fs::read(&path)) {
            left = left.saturating_sub(data.len() as u64);
            files.push((name.to_string_lossy().into_owned(), data));
        }
    }
    files
}

#[tauri::command]
pub fn hold_dragged_files(held: tauri::State<HeldFiles>) {
    *held.0.lock().unwrap() = read_temporary(dragged_paths());
}

#[tauri::command]
pub fn release_dragged_files(held: tauri::State<HeldFiles>) {
    held.0.lock().unwrap().clear();
}

#[tauri::command]
pub fn take_dragged_file(held: tauri::State<HeldFiles>, name: String) -> Result<Response, String> {
    let mut files = held.0.lock().unwrap();
    let index = files
        .iter()
        .position(|(file_name, _)| *file_name == name)
        .ok_or("no copy of this file")?;
    Ok(Response::new(files.swap_remove(index).1))
}

/// Downloads an image, video or audio file. Returns its type, a line break and its data.
#[tauri::command]
pub async fn download_media(url: String) -> Result<Response, String> {
    download(&url).await.map(Response::new)
}

async fn download(url: &str) -> Result<Vec<u8>, String> {
    let url = reqwest::Url::parse(url).map_err(|e| e.to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("not a web address".into());
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent("Mozilla/5.0")
        .build()
        .map_err(|e| e.to_string())?;
    let mut response = client
        .get(url)
        .header("Accept", "image/*,video/*,audio/*")
        .send()
        .await
        .and_then(|response| response.error_for_status())
        .map_err(|e| e.to_string())?;

    let media_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if !["image/", "video/", "audio/"].iter().any(|kind| media_type.starts_with(kind)) {
        return Err("not media".into());
    }

    let mut data = format!("{media_type}\n").into_bytes();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if (data.len() + chunk.len()) as u64 > MAX_BYTES {
            return Err("too large".into());
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}
