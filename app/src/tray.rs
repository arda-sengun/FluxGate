//! Saatin yanındaki simge; yalnızca kullanıcı isterse. Pencere kapalıyken de durumu
//! gösterir, açıp kapatabilir.
use crate::{link, quit, show_window, Shared};
use mydpi_ipc::{Power, Request, State};
use std::sync::Mutex;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{include_image, AppHandle, Manager, Wry};

const ID: &str = "tepsi";
const ON: Image<'_> = include_image!("icons/acik.png");
const OFF: Image<'_> = include_image!("icons/kapali.png");

struct Items {
    power: MenuItem<Wry>,
    show: MenuItem<Wry>,
    quit: MenuItem<Wry>,
    menu: Menu<Wry>,
    /// Aynı anda gelen iki haber iki simge oluşturmasın.
    building: Mutex<()>,
}

pub fn prepare(app: &AppHandle) -> tauri::Result<()> {
    let item = |id: &str| MenuItem::with_id(app, id, "", true, None::<&str>);
    let (power, show, quit) = (item("guc")?, item("goster")?, item("cik")?);
    let menu = Menu::with_items(app, &[&power, &show, &quit])?;
    app.manage(Items { power, show, quit, menu, building: Mutex::new(()) });
    Ok(())
}

fn build(app: &AppHandle, menu: &Menu<Wry>) -> tauri::Result<TrayIcon> {
    TrayIconBuilder::with_id(ID)
        .icon(OFF)
        .menu(menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "guc" => toggle(app),
            "goster" => show_window(app),
            "cik" => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        })
        .build(app)
}

fn is_off(state: Option<&State>) -> bool {
    state.is_none_or(|s| matches!(s.power, Power::Off | Power::Stopping | Power::Taken))
}

fn toggle(app: &AppHandle) {
    let on = is_off(crate::lock(&app.state::<Shared>().state).as_ref().ok());
    std::thread::spawn(move || link::ask(&Request::Power { on }));
}

/// `wanted`: kullanıcı simge istiyor.
pub fn update(app: &AppHandle, wanted: bool, state: Option<&State>, turkish: bool) {
    let items = app.state::<Items>();
    let _building = crate::lock(&items.building);
    if !wanted {
        app.remove_tray_by_id(ID);
        return;
    }
    let tray = match app.tray_by_id(ID).map_or_else(|| build(app, &items.menu), Ok) {
        Ok(tray) => tray,
        Err(e) => return eprintln!("simge gösterilemedi: {e}"),
    };
    let say = |tr: &'static str, en: &'static str| if turkish { tr } else { en };
    let status = match state.map(|s| s.power) {
        None => say("Bağlı değil", "Not connected"),
        Some(Power::Off) => say("Kapalı", "Off"),
        Some(Power::Starting) => say("Açılıyor", "Turning on"),
        Some(Power::On) => say("Açık", "On"),
        Some(Power::Stopping) => say("Kapanıyor", "Turning off"),
        Some(Power::Paused) => say("Duraklatıldı", "Paused"),
        Some(Power::Error) => say("Açılamadı", "Couldn't turn on"),
        Some(Power::Taken) => say("Durduruldu", "Stopped"),
    };
    let power = if is_off(state) { say("Aç", "Turn on") } else { say("Kapat", "Turn off") };
    let _ = items.power.set_text(power);
    let _ = items.power.set_enabled(state.is_some());
    let _ = items.show.set_text(say("Pencereyi göster", "Show window"));
    let _ = items.quit.set_text(say("Çık ve tamamen kapat", "Quit and turn off"));
    let on = state.is_some_and(|s| s.power == Power::On);
    let _ = tray.set_icon(Some(if on { ON } else { OFF }));
    let _ = tray.set_tooltip(Some(format!("FluxGate: {status}")));
}
