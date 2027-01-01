//! The window of Fleet Desktop and the commands it calls, on a computer and on a phone.
use crate::desktop::{Cursor, Feed, History, HistoryKey};
use crate::{Failure, Snapshot, Target, web_link};

#[cfg(target_os = "android")]
pub(crate) mod phone;

/// A computer reads its own sources: it has no host to pair with.
#[cfg(not(target_os = "android"))]
mod phone {
    use crate::Failure;

    pub fn alert(_: tauri::AppHandle) {}

    #[tauri::command]
    pub fn phone_status() -> Option<()> {
        None
    }

    #[tauri::command]
    pub fn phone_scan() -> Result<(), Failure> {
        Err(Failure::Unavailable)
    }

    #[tauri::command]
    pub fn phone_pair_start() -> Result<(), Failure> {
        Err(Failure::Unavailable)
    }

    #[tauri::command]
    pub fn phone_pair_wait() -> Result<(), Failure> {
        Err(Failure::Unavailable)
    }

    #[tauri::command]
    pub fn phone_pair_cancel() -> Result<(), Failure> {
        Err(Failure::Unavailable)
    }

    #[tauri::command]
    pub fn phone_forget() -> Result<(), Failure> {
        Err(Failure::Unavailable)
    }

    #[tauri::command]
    pub fn phone_vibrate() -> Result<(), Failure> {
        Err(Failure::Unavailable)
    }
}

#[tauri::command]
async fn snapshot(
    app: tauri::AppHandle,
    target: Target,
    cursor: Option<Cursor>,
    threads: Option<Vec<String>>,
) -> Result<Snapshot, Failure> {
    let snapshot = crate::read(target, cursor, threads.unwrap_or_default()).await?;
    phone::alert(app);
    Ok(snapshot)
}

#[tauri::command]
async fn feed(
    target: Target,
    cursor: Cursor,
    before: Option<u64>,
    after: Option<u64>,
) -> Result<Feed, Failure> {
    crate::feed(target, cursor, before, after).await
}

#[tauri::command]
async fn reviews(target: Target, before: HistoryKey) -> Result<History, Failure> {
    crate::reviews(target, before).await
}

#[tauri::command]
async fn exchange(
    target: Target,
    request: crate::conversation::Request,
) -> Result<crate::conversation::Reply, Failure> {
    crate::conversation::exchange(target, request).await
}

#[tauri::command]
async fn save_attachments(
    target: Target,
    operation: String,
    files: Vec<crate::attachments::AttachmentUpload>,
) -> Result<Vec<crate::attachments::SavedAttachment>, Failure> {
    crate::attachments::save_attachments(target, &operation, files)
}

#[tauri::command]
async fn read_attachment_preview(path: String) -> Result<String, Failure> {
    crate::attachments::read_attachment_preview(&path)
}

pub fn run() -> tauri::Result<()> {
    let app = tauri::Builder::default();
    #[cfg(target_os = "android")]
    let app = app
        .plugin(phone::keys())
        .plugin(phone::alerts())
        .plugin(phone::shell());
    app.invoke_handler(tauri::generate_handler![
        web_link::open_web_link,
        snapshot,
        feed,
        reviews,
        exchange,
        save_attachments,
        read_attachment_preview,
        phone::phone_status,
        phone::phone_scan,
        phone::phone_pair_start,
        phone::phone_pair_wait,
        phone::phone_pair_cancel,
        phone::phone_forget,
        phone::phone_vibrate
    ])
    .build(tauri::generate_context!())?
    .run(|_, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            crate::close_idle_sessions();
        }
    });
    Ok(())
}

#[cfg(mobile)]
#[tauri::mobile_entry_point]
fn start() {
    run().expect("the window opens");
}
