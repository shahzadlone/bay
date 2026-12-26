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

// WebKitGTK does not consistently forward DOM live-region changes to Orca.
// Only announce a supplied row or the empty result, never caller-supplied text.
#[tauri::command]
fn announce(window: tauri::WebviewWindow, state: State<'_, Snapshot>, id: Option<String>) -> bool {
    #[cfg(target_os = "linux")]
    {
        use gtk::{glib::subclass::SignalId, prelude::*};
        let Ok(host) = window.gtk_window() else {
            return false;
        };
        let Some(accessible) = host.accessible().filter(|_| host.is_active()) else {
            return false;
        };
        let message = match id {
            Some(id) => {
                let Some(row) = state.rows.iter().find(|row| row.id == id) else {
                    return false;
                };
                let attention = if row.attention {
                    ", needs attention"
                } else {
                    ""
                };
                let mut label = format!(
                    "Selected: {}, {}, {}{attention}",
                    row.name, row.mode, row.phase
                );
                if state
                    .rows
                    .iter()
                    .any(|other| other.name == row.name && other.id != row.id)
                {
                    label.push_str(", UUID ");
                    label.push_str(&row.id);
                }
                label
            }
            None if state.rows.is_empty() => "No workspaces in this snapshot.".to_owned(),
            None => "No matching workspaces. Press Esc to clear the search.".to_owned(),
        };
        if SignalId::lookup("notification", accessible.type_()).is_some() {
            // Check the runtime signal instead of requiring ATK 2.50 at build time.
            const ATK_LIVE_POLITE: i32 = 1;
            accessible.emit_by_name::<()>("notification", &[&message, &ATK_LIVE_POLITE]);
            return true;
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (window, state, id);
    false
}

// WebKitGTK does not always map the GTK 3 desktop theme to prefers-contrast.
// Only pass a fixed palette choice at startup, never the desktop setting itself.
#[cfg(target_os = "linux")]
fn contrast_script() -> &'static str {
    use gtk::prelude::*;
    let theme = gtk::Settings::default().and_then(|settings| settings.gtk_theme_name());
    match theme.as_deref() {
        Some("HighContrast") => "window.bayContrast = 'light';",
        Some("HighContrastInverse") => "window.bayContrast = 'dark';",
        _ => "",
    }
}

fn main() -> Result<(), String> {
    let input = bay_inspector_model::read().map_err(|error| error.to_string())?;
    tauri::Builder::default()
        .manage(input)
        .invoke_handler(tauri::generate_handler![snapshot, announce])
        .setup(|app| {
            let builder =
                WebviewWindowBuilder::new(app, "inspector", WebviewUrl::App("index.html".into()));
            #[cfg(target_os = "linux")]
            let builder = builder.initialization_script(contrast_script());
            builder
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
