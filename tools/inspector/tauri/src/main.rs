use bay_inspector_model::Snapshot;
use tauri::{State, WebviewUrl, WebviewWindowBuilder, webview::NewWindowResponse};

// Tauri loads the bundled index at the root of its internal origin.
#[cfg(target_os = "windows")]
const INDEX: &str = "http://tauri.localhost/";
#[cfg(not(target_os = "windows"))]
const INDEX: &str = "tauri://localhost/";

#[tauri::command]
fn snapshot(state: State<'_, Snapshot>) -> &Snapshot {
    state.inner()
}

fn main() -> Result<(), String> {
    let input = bay_inspector_model::read().map_err(|error| error.to_string())?;
    tauri::Builder::default()
        .manage(input)
        .invoke_handler(tauri::generate_handler![snapshot])
        .setup(|app| {
            WebviewWindowBuilder::new(app, "inspector", WebviewUrl::App("index.html".into()))
                .title("Bay Inspector")
                .inner_size(1080.0, 740.0)
                .prevent_overflow()
                .incognito(true)
                .devtools(false)
                .on_navigation(|url| url.as_str() == INDEX)
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .on_download(|_, _| false)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .map_err(|error| error.to_string())
}
