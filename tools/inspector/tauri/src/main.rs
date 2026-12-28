use bay_inspector_model::{COMMANDS, Example, Feed, Snapshot};
use tauri::{State, WebviewUrl, WebviewWindowBuilder, webview::NewWindowResponse};

// Tauri loads the bundled index at the root of its internal origin.
#[cfg(target_os = "windows")]
const INDEX: &str = "http://tauri.localhost/";
#[cfg(not(target_os = "windows"))]
const INDEX: &str = "tauri://localhost/";

#[tauri::command]
fn snapshot(
    state: State<'_, Feed>,
    previous: Option<String>,
) -> (
    &'static str,
    bool,
    Option<Snapshot>,
    Option<&'static [Example]>,
) {
    let (status, frame) = state.latest();
    let changed = previous.as_deref() != Some(frame.captured.as_str());
    (
        status.label(),
        status.active(),
        changed.then(|| frame.as_ref().clone()),
        previous.is_none().then_some(COMMANDS),
    )
}

// WebKitGTK does not consistently forward DOM live-region changes to Orca.
// Only announce a supplied row or the empty result, never caller-supplied text.
#[tauri::command]
fn announce(
    window: tauri::WebviewWindow,
    state: State<'_, Feed>,
    id: Option<String>,
    captured: String,
    missing: bool,
) -> bool {
    let (_, state) = state.latest();
    if state.captured != captured {
        return false;
    }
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
            None if missing => "Selection no longer available. Choose a workspace.".to_owned(),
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
// Only pass fixed palette choices, never the desktop setting itself.
#[cfg(target_os = "linux")]
fn contrast_script(settings: &gtk::Settings) -> &'static str {
    use gtk::prelude::*;
    match settings.gtk_theme_name().as_deref() {
        Some("HighContrast") => {
            "window.bayContrast = 'light'; window.dispatchEvent(new Event('bay-contrast'));"
        }
        Some("HighContrastInverse") => {
            "window.bayContrast = 'dark'; window.dispatchEvent(new Event('bay-contrast'));"
        }
        _ => "window.bayContrast = ''; window.dispatchEvent(new Event('bay-contrast'));",
    }
}

fn main() -> Result<(), String> {
    let input = Feed::open().map_err(|error| error.to_string())?;
    tauri::Builder::default()
        .manage(input)
        .invoke_handler(tauri::generate_handler![snapshot, announce])
        .setup(|app| {
            let builder =
                WebviewWindowBuilder::new(app, "inspector", WebviewUrl::App("index.html".into()));
            #[cfg(target_os = "linux")]
            let builder = if let Some(settings) = gtk::Settings::default() {
                // Re-sample after navigation: GTK may change while the initial
                // document is loading, before it can receive a notification.
                builder
                    .initialization_script(contrast_script(&settings))
                    .on_page_load(|window, page| {
                        if matches!(page.event(), tauri::webview::PageLoadEvent::Finished) {
                            let target = window.clone();
                            let _ = window.run_on_main_thread(move || {
                                if let Some(settings) = gtk::Settings::default() {
                                    let _ = target.eval(contrast_script(&settings));
                                }
                            });
                        }
                    })
            } else {
                builder
            };
            let _window = builder
                .title("Bay Inspector")
                .inner_size(1080.0, 740.0)
                .prevent_overflow()
                .incognito(true)
                .devtools(false)
                .on_navigation(|url| url.as_str() == INDEX)
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .on_download(|_, _| false)
                .build()?;
            #[cfg(target_os = "linux")]
            if let Some(settings) = gtk::Settings::default() {
                use gtk::prelude::*;
                settings.connect_notify_local(Some("gtk-theme-name"), move |settings, _| {
                    let _ = _window.eval(contrast_script(settings));
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .map_err(|error| error.to_string())
}
