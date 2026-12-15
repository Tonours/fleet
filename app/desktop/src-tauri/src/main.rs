mod web_link;
use fleet_desktop::desktop::{Cursor, Feed, History, HistoryKey};
use fleet_desktop::{Failure, Snapshot, Target};

#[tauri::command]
async fn snapshot(
    target: Target,
    cursor: Option<Cursor>,
    threads: Option<Vec<String>>,
) -> Result<Snapshot, Failure> {
    fleet_desktop::read(target, cursor, threads.unwrap_or_default()).await
}

#[tauri::command]
async fn feed(
    target: Target,
    cursor: Cursor,
    before: Option<u64>,
    after: Option<u64>,
) -> Result<Feed, Failure> {
    fleet_desktop::feed(target, cursor, before, after).await
}

#[tauri::command]
async fn reviews(target: Target, before: HistoryKey) -> Result<History, Failure> {
    fleet_desktop::reviews(target, before).await
}

#[tauri::command]
async fn exchange(
    target: Target,
    request: fleet_desktop::conversation::Request,
) -> Result<fleet_desktop::conversation::Reply, Failure> {
    fleet_desktop::conversation::exchange(target, request).await
}

#[tauri::command]
async fn save_attachments(
    target: Target,
    operation: String,
    files: Vec<fleet_desktop::attachments::AttachmentUpload>,
) -> Result<Vec<fleet_desktop::attachments::SavedAttachment>, Failure> {
    fleet_desktop::attachments::save_attachments(target, &operation, files)
}

#[tauri::command]
async fn read_attachment_preview(path: String) -> Result<String, Failure> {
    fleet_desktop::attachments::read_attachment_preview(&path)
}

fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            web_link::open_web_link,
            snapshot,
            feed,
            reviews,
            exchange,
            save_attachments,
            read_attachment_preview
        ])
        .build(tauri::generate_context!())?
        .run(|_, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                fleet_desktop::close_idle_sessions();
            }
        });
    Ok(())
}
