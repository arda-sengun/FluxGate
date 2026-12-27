//! Normal yetkiyle çalışan arayüz: pencere ve isteğe bağlı simge. Pencere kapanınca bu
//! süreç de biter, motoru servis arkada çalıştırır. Paketlerle işi yoktur, servise
//! yalnızca `mydpi_ipc::Request` içindekileri söyleyebilir.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod link;
mod prefs;
mod tray;

use link::Problem;
use mydpi_ipc::{Config, Request, State};
use prefs::{Prefs, Theme};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

const WINDOW: &str = "main";
const NEWS: &str = "durum";
const PACKS: [(&str, &str); 2] = [
    ("discord", include_str!("../../lists/discord.txt")),
    ("roblox", include_str!("../../lists/roblox.txt")),
];

struct Shared {
    prefs_path: PathBuf,
    prefs: Mutex<Prefs>,
    state: Mutex<Result<State, Problem>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Pencerenin bildiği her şey.
#[derive(Clone, Serialize)]
struct View {
    state: Option<State>,
    problem: Option<Problem>,
    prefs: Prefs,
    turkish: bool,
    packs: Vec<Pack>,
}

#[derive(Clone, Serialize)]
struct Pack {
    id: &'static str,
    hosts: Vec<&'static str>,
}

fn view(app: &AppHandle) -> View {
    let shared = app.state::<Shared>();
    let state = lock(&shared.state).clone();
    let prefs = *lock(&shared.prefs);
    let hosts = |text: &'static str| {
        text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
    };
    View {
        problem: state.as_ref().err().copied(),
        state: state.ok(),
        turkish: prefs.is_turkish(),
        prefs,
        packs: PACKS.iter().map(|&(id, text)| Pack { id, hosts: hosts(text) }).collect(),
    }
}

/// Pencereye ve simgeye son durumu bildirir.
fn publish(app: &AppHandle) {
    let view = view(app);
    tray::update(app, view.prefs.tray, view.state.as_ref(), view.turkish);
    let _ = app.emit_to(WINDOW, NEWS, view);
}

/// Yanıt, isteğin sonucunu da içeren son durumdur.
async fn ask(request: Request) -> Result<State, String> {
    let reply = tauri::async_runtime::spawn_blocking(move || link::ask(&request)).await;
    reply.map_err(|e| e.to_string())?
}

#[tauri::command]
fn look(app: AppHandle) -> View {
    view(&app)
}

#[tauri::command]
async fn power(on: bool) -> Result<State, String> {
    ask(Request::Power { on }).await
}

#[tauri::command]
async fn configure(config: Config) -> Result<State, String> {
    ask(Request::Configure { config }).await
}

#[tauri::command]
async fn tune() -> Result<State, String> {
    ask(Request::Tune).await
}

#[tauri::command]
async fn set_prefs(app: AppHandle, prefs: Prefs) -> Result<(), String> {
    let shared = app.state::<Shared>();
    let old = *lock(&shared.prefs);
    if old.tray != prefs.tray {
        prefs::show_at_logon(prefs.tray).map_err(|e| e.to_string())?;
    }
    prefs.save(&shared.prefs_path).map_err(|e| e.to_string())?;
    *lock(&shared.prefs) = prefs;
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.set_theme(window_theme(prefs.theme));
    }
    publish(&app);
    Ok(())
}

fn window_theme(theme: Theme) -> Option<tauri::Theme> {
    match theme {
        Theme::System => None,
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
    }
}

/// Pencere kapanınca yok edilir, burada yeniden kurulur: yalnızca simge dururken
/// tarayıcı bileşeni bellekte ve işlemcide yer tutmaz.
fn show_window(app: &AppHandle) {
    // Windows'ta pencere kurmak, ana iş parçacığını bekleten yerden yapılırsa kilitlenir.
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(window) = app.get_webview_window(WINDOW) {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            return;
        }
        let theme = window_theme(lock(&app.state::<Shared>().prefs).theme);
        let page = WebviewUrl::App("index.html".into());
        let built = WebviewWindowBuilder::new(&app, WINDOW, page)
            .title("FluxGate")
            .inner_size(420.0, 700.0)
            .min_inner_size(420.0, 560.0)
            .max_inner_size(420.0, 860.0)
            .maximizable(false)
            .minimizable(false)
            .theme(theme)
            .center()
            // Boş beyaz pencere görünmesin.
            .visible(false)
            .on_page_load(|window, load| {
                if load.event() == tauri::webview::PageLoadEvent::Finished {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            })
            .build();
        if let Err(e) = built {
            eprintln!("pencere açılamadı: {e}");
        }
    });
}

/// Uygulamadan tamamen çıkış: motor ve sürücü de kapanır.
fn quit(app: &AppHandle) {
    link::turn_off_if_running();
    app.exit(0);
}

fn main() {
    let at_logon = std::env::args().any(|a| a == prefs::AT_LOGON);
    let app = tauri::Builder::default()
        // İkinci kez açılırsa yenisi kapanır, var olan pencere öne gelir.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_window(app)))
        .invoke_handler(tauri::generate_handler![look, power, configure, tune, set_prefs])
        .setup(move |app| {
            let prefs_path = app.path().app_config_dir()?.join("tercihler.json");
            let prefs = Prefs::load(&prefs_path);
            if at_logon && !prefs.tray {
                // Gösterilecek simge yok; kayıt eskiden kalmış.
                std::process::exit(0);
            }
            app.manage(Shared {
                prefs: Mutex::new(prefs),
                prefs_path,
                state: Mutex::new(Err(Problem::Connecting)),
            });
            let handle = app.handle().clone();
            tray::prepare(&handle)?;
            publish(&handle);
            if !at_logon {
                show_window(&handle);
            }
            std::thread::spawn(move || {
                link::follow(|state| {
                    let shared = handle.state::<Shared>();
                    let is_new = {
                        let mut last = lock(&shared.state);
                        let is_new = *last != state;
                        *last = state;
                        is_new
                    };
                    if is_new {
                        publish(&handle);
                    }
                });
            });
            Ok(())
        })
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            eprintln!("açılamadı: {e}");
            std::process::exit(1);
        }
    };
    app.run(|app, event| {
        // `code: None`: son pencere kapandı. Simge yoksa süreç de biter.
        if let RunEvent::ExitRequested { code: None, api, .. } = event {
            if lock(&app.state::<Shared>().prefs).tray {
                api.prevent_exit();
            }
        }
    });
}
