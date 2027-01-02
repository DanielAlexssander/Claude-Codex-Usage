//! Ícone na bandeja (Windows) / barra de menus (macOS).

use crate::monitor;
use crate::state::AppState;
use crate::windows::{self, tray_anchor};
use std::cell::Cell;
use std::sync::Mutex;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_autostart::ManagerExt;

pub const TRAY_ID: &str = "main";

pub struct TrayItems {
    pub widget: CheckMenuItem<Wry>,
    pub share: CheckMenuItem<Wry>,
    pub autostart: CheckMenuItem<Wry>,
}
pub struct TrayHandles(pub Mutex<Option<TrayItems>>);

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let (widget_visible, on_share) = {
        let s = app.state::<AppState>().settings.lock().unwrap().clone();
        (s.widget_visible, !s.hide_on_share)
    };
    let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);

    let open = MenuItem::with_id(app, "open", "Abrir painel de uso", true, None::<&str>)?;
    let terminals = MenuItem::with_id(app, "monitor", "Ver agentes", true, None::<&str>)?;
    let refresh = MenuItem::with_id(app, "refresh", "Atualizar agora", true, None::<&str>)?;
    let widget = CheckMenuItem::with_id(app, "widget", "Mostrar widget flutuante", true, widget_visible, None::<&str>)?;
    let reset = MenuItem::with_id(app, "reset_pos", "Recolocar widget no canto", true, None::<&str>)?;
    let share = CheckMenuItem::with_id(app, "share", "Aparecer em transmissão de tela", true, on_share, None::<&str>)?;
    let autostart = CheckMenuItem::with_id(app, "autostart", "Iniciar com o sistema", true, autostart_on, None::<&str>)?;
    let web = MenuItem::with_id(app, "web", "Abrir claude.ai › Uso", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Sair", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &terminals, &refresh, &sep1, &widget, &reset, &share, &autostart, &web, &sep2, &quit])?;

    app.manage(TrayHandles(Mutex::new(Some(TrayItems { widget: widget.clone(), share: share.clone(), autostart: autostart.clone() }))));

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Claude + Codex Usage")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => windows::show_panel(app, None),
            "monitor" => {
                // criar janela dentro do evento do menu trava no Windows: vai para a runtime assíncrona
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    // a falha já fica registrada no log por `monitor::open`
                    let _ = monitor::open(&app);
                });
            }
            "refresh" => request_refresh(app),
            "widget" => {
                let st = app.state::<AppState>();
                let v = {
                    let mut s = st.settings.lock().unwrap();
                    s.widget_visible = !s.widget_visible;
                    s.widget_visible
                };
                st.save_settings_now();
                windows::set_widget_visible(app, v);
                sync_checks(app);
                crate::emit_settings(app);
            }
            "reset_pos" => {
                windows::default_widget_position(app);
                windows::set_widget_visible(app, true);
                let st = app.state::<AppState>();
                st.settings.lock().unwrap().widget_visible = true;
                st.save_settings_now();
                sync_checks(app);
            }
            "share" => {
                let hidden = app.state::<AppState>().settings.lock().unwrap().hide_on_share;
                crate::presentation::set_visible_on_share(app, hidden);
            }
            "autostart" => {
                let on = app.autolaunch().is_enabled().unwrap_or(false);
                crate::apply_autostart(app, !on);
                sync_checks(app);
                crate::emit_settings(app);
            }
            "web" => {
                use tauri_plugin_opener::OpenerExt;
                let _ = app.opener().open_url("https://claude.ai/settings/usage", None::<&str>);
            }
            "quit" => {
                app.state::<AppState>().save_settings_now();
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } = event {
                let app = tray.app_handle();
                let scale = app.primary_monitor().ok().flatten().map(|m| m.scale_factor()).unwrap_or(1.0);
                let pos = rect.position.to_physical::<f64>(scale);
                let size = rect.size.to_physical::<u32>(scale);
                windows::toggle_panel(app, Some(tray_anchor(pos, size)));
            }
        });
    if let Some(icon) = tray_icon(app) {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    Ok(())
}

/// No Windows a bandeja tem de 16 a 32 px: usa o desenho de traço mais grosso, feito para esse tamanho
/// (o ícone da janela é o de 256 px, que reduzido perde os traços finos).
fn tray_icon(app: &AppHandle) -> Option<tauri::image::Image<'static>> {
    if cfg!(target_os = "windows") {
        return Some(tauri::include_image!("icons/32x32.png"));
    }
    app.default_window_icon().map(|icon| icon.clone().to_owned())
}

pub fn request_refresh(app: &AppHandle) {
    let st = app.state::<AppState>();
    st.force_api.store(true, std::sync::atomic::Ordering::Relaxed);
    st.wake.notify_one();
}

pub fn sync_checks(app: &AppHandle) {
    let (visible, on_share) = {
        let s = app.state::<AppState>().settings.lock().unwrap().clone();
        (s.widget_visible, !s.hide_on_share)
    };
    let auto = app.autolaunch().is_enabled().unwrap_or(false);
    if let Some(h) = app.try_state::<TrayHandles>() {
        if let Some(items) = h.0.lock().unwrap().as_ref() {
            let _ = items.widget.set_checked(visible);
            let _ = items.share.set_checked(on_share);
            let _ = items.autostart.set_checked(auto);
        }
    }
}

thread_local! {
    /// Último texto aplicado ao ícone com sucesso.
    static SHOWN_TIP: Cell<Option<String>> = const { Cell::new(None) };
}

/// Aplica `tip` só se for diferente do que já está lá (refazer o mesmo é uma ida ao Explorer à toa);
/// se `apply` falhar, a próxima atualização tenta de novo.
fn apply_if_changed(shown: &mut Option<String>, tip: String, apply: impl FnOnce(&str) -> bool) {
    if shown.as_deref() != Some(tip.as_str()) {
        *shown = apply(&tip).then_some(tip);
    }
}

/// Atualiza tooltip (Windows) e título na barra de menus (macOS) com os percentuais.
pub fn update(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    let st = app.state::<AppState>();
    let snap = st.snapshot.lock().unwrap();
    let u = snap.usage.as_ref();
    let five = u.and_then(|u| crate::api::utilization(u, "five_hour"));
    let week = u.and_then(|u| crate::api::utilization(u, "seven_day"));
    let mut tip = String::from("Claude + Codex Usage");
    if let Some(f) = five {
        tip.push_str(&format!("\nSessão (5h): {:.0}%", f.floor()));
    }
    if let Some(w) = week {
        tip.push_str(&format!("\nSemanal: {:.0}%", w.floor()));
    }
    if let Some(e) = &snap.error {
        if snap.usage.is_none() {
            tip.push_str(&format!("\n⚠ {}", e.message.chars().take(60).collect::<String>()));
        }
    }
    drop(snap);
    if let Some(version) = app.try_state::<crate::updates::Updates>().and_then(|u| u.version()) {
        tip.push_str(&format!("\nVersão {version} disponível"));
    }
    // o título (macOS) sai do mesmo percentual que está no texto: muda junto com ele
    let _ = app.run_on_main_thread(move || {
        SHOWN_TIP.with(|cell| {
            let mut shown = cell.take();
            apply_if_changed(&mut shown, tip, |tip| {
                #[cfg(target_os = "macos")]
                {
                    let _ = tray.set_title(five.map(|f| format!("{:.0}%", f.floor())));
                }
                tray.set_tooltip(Some(tip)).is_ok()
            });
            cell.set(shown);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_tooltip_is_applied_only_once_unless_it_failed() {
        let mut shown = None;
        let mut applied = Vec::new();
        for (tip, works) in [("a", true), ("a", true), ("b", false), ("b", true), ("b", true), ("a", true)] {
            apply_if_changed(&mut shown, tip.into(), |t| {
                applied.push(t.to_string());
                works
            });
        }
        assert_eq!(applied, ["a", "b", "b", "a"]);
    }
}
