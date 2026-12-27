#[tauri::command]
pub fn exit_app(app: tauri::AppHandle) {
    app.exit(0);
}

#[derive(serde::Serialize)]
pub struct WindowGeometry {
    outer: Option<tauri::PhysicalSize<u32>>,
    position: Option<tauri::PhysicalPosition<i32>>,
    monitor: Option<tauri::Monitor>,
}

// Tauri converts the monitor handle to its work area on the calling thread.
// Keep that GDK access on the GTK thread and sample all geometry in one IPC.
#[tauri::command]
pub async fn window_geometry(window: tauri::Window) -> Result<WindowGeometry, String> {
    let (send, receive) = tokio::sync::oneshot::channel();
    let target = window.clone();
    window
        .run_on_main_thread(move || {
            let _ = send.send(WindowGeometry {
                outer: target.outer_size().ok(),
                position: target.outer_position().ok(),
                monitor: target.current_monitor().ok().flatten(),
            });
        })
        .map_err(|e| e.to_string())?;
    receive.await.map_err(|e| e.to_string())
}
