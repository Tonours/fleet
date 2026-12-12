use fleet_desktop::{Failure, Snapshot, Target};

#[tauri::command]
async fn snapshot(target: Target) -> Result<Snapshot, Failure> {
    fleet_desktop::snapshot(target).await
}

fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![snapshot])
        .run(tauri::generate_context!())
}
