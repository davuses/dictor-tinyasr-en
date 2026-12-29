pub mod import;
pub mod overlay;
pub mod settings;
pub mod tray;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use gtk4::glib;

use crate::app::coordinator::AppCoordinator;
use crate::app::single_instance::{IpcCommand, IpcReply, SingleInstanceGuard};
use crate::asr::engine::AsrEngine;
use crate::ui::theme::{Rgba, ThemeMode, ThemePalette};

pub const APP_ID: &str = "com.tinyasr.dictor";

#[derive(Clone, Copy)]
pub struct WakeHandle;

impl WakeHandle {
    pub fn post(self) {
        glib::idle_add_once(|| {
            COORDINATOR.with(|slot| {
                if let Ok(mut guard) = slot.try_borrow_mut()
                    && let Some(app) = guard.as_mut()
                {
                    app.drain_and_sync_linux();
                }
            });
        });
    }
}

thread_local! {
    static COORDINATOR: RefCell<Option<Box<AppCoordinator>>> = const { RefCell::new(None) };
    static SHOULD_QUIT: Cell<bool> = const { Cell::new(false) };
    static MAIN_LOOP: RefCell<Option<glib::MainLoop>> = const { RefCell::new(None) };
    static CSS_PROVIDER: RefCell<Option<gtk4::CssProvider>> = const { RefCell::new(None) };
    static ACTIVE_THEME: Cell<Option<ThemeMode>> = const { Cell::new(None) };
}

pub fn request_quit() {
    SHOULD_QUIT.with(|q| q.set(true));
    MAIN_LOOP.with(|slot| {
        if let Some(lp) = slot.borrow().as_ref() {
            lp.quit();
        }
    });
}

/// Определяет системную тему через `org.freedesktop.portal.Settings` с fallback на GTK4.
pub fn detect_system_theme() -> ThemeMode {
    if let Ok(conn) = zbus::blocking::Connection::session()
        && let Ok(reply) = conn.call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "ReadOne",
            &("org.freedesktop.appearance", "color-scheme"),
        )
        && let Ok(val) = reply.body().deserialize::<zbus::zvariant::OwnedValue>()
        && let Ok(scheme) = u32::try_from(&val)
    {
        return if scheme == 1 {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
    }
    if let Some(settings) = gtk4::Settings::default()
        && settings.is_gtk_application_prefer_dark_theme()
    {
        return ThemeMode::Dark;
    }
    ThemeMode::Light
}

fn css_rgba(c: Rgba) -> String {
    let r = (c.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (c.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (c.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("rgba({r}, {g}, {b}, {:.3})", c.a.clamp(0.0, 1.0))
}

pub fn build_theme_css(palette: &ThemePalette) -> String {
    format!(
        "window.dictor-window {{ background-color: {wbg}; color: {tp}; }}\n\
         .dictor-card {{ background-color: {cbg}; border: 1px solid {brd}; border-radius: 12px; padding: 12px; }}\n\
         .dictor-banner {{ background-color: {ws}; border: 1px solid {warn}; border-radius: 10px; padding: 8px 10px; color: {tp}; }}\n\
         .dictor-title {{ font-weight: 700; font-size: 16px; color: {tp}; }}\n\
         .dictor-section {{ font-weight: 600; font-size: 12px; color: {ts}; }}\n\
         .dictor-muted {{ font-size: 12px; color: {tm}; }}\n\
         .dictor-keycap {{ background-color: {sbg}; border: 1px solid {brds}; border-radius: 6px; padding: 4px 10px; font-weight: 600; color: {tp}; }}\n\
         button.dictor-accent {{ background-image: none; background-color: {acc}; color: {afg}; border-radius: 8px; border: none; padding: 6px 12px; font-weight: 600; }}\n\
         button.dictor-accent:hover {{ background-color: {acch}; }}\n\
         button.dictor-seg {{ background-image: none; background-color: {sbg}; color: {tp}; border: 1px solid {brd}; border-radius: 8px; padding: 5px 10px; }}\n\
         button.dictor-seg:checked {{ background-color: {accs}; color: {acc}; border-color: {acc}; font-weight: 600; }}\n\
         button.dictor-danger {{ background-image: none; background-color: {ds}; color: {dng}; border: 1px solid {dng}; border-radius: 8px; padding: 6px 12px; }}\n\
         .dictor-drop {{ background-color: {sbg}; border: 2px dashed {brds}; border-radius: 10px; padding: 14px; }}\n\
         .dictor-drop-active {{ background-color: {accs}; border-color: {acc}; }}\n\
         textview.dictor-transcript, textview.dictor-transcript text {{ background-color: {sbg}; color: {tp}; border-radius: 8px; }}\n",
        wbg = css_rgba(palette.window_bg),
        cbg = css_rgba(palette.card_bg),
        sbg = css_rgba(palette.subtle_bg),
        brd = css_rgba(palette.border),
        brds = css_rgba(palette.border_strong),
        tp = css_rgba(palette.text_primary),
        ts = css_rgba(palette.text_secondary),
        tm = css_rgba(palette.text_muted),
        acc = css_rgba(palette.accent),
        acch = css_rgba(palette.accent_hover),
        accs = css_rgba(palette.accent_soft),
        afg = css_rgba(palette.accent_fg),
        warn = css_rgba(palette.warning),
        ws = css_rgba(palette.warning_soft),
        dng = css_rgba(palette.danger),
        ds = css_rgba(palette.danger_soft),
    )
}

pub fn apply_theme_if_changed(force: bool) -> ThemeMode {
    let mode = detect_system_theme();
    let changed = ACTIVE_THEME.with(|cell| {
        if !force && cell.get() == Some(mode) {
            return false;
        }
        cell.set(Some(mode));
        true
    });
    if !changed {
        return mode;
    }
    if let Some(settings) = gtk4::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(mode == ThemeMode::Dark);
    }
    let css = build_theme_css(&ThemePalette::for_mode(mode));
    CSS_PROVIDER.with(|slot| {
        let mut guard = slot.borrow_mut();
        let provider = guard.get_or_insert_with(|| {
            let p = gtk4::CssProvider::new();
            if let Some(display) = gtk4::gdk::Display::default() {
                gtk4::style_context_add_provider_for_display(
                    &display,
                    &p,
                    gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
                );
            }
            p
        });
        provider.load_from_data(&css);
    });
    mode
}

/// Проверяет доступность D-Bus службы уведомлений `org.freedesktop.Notifications`.
pub fn notifications_available() -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else {
        return false;
    };
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &("org.freedesktop.Notifications",),
    )
    .ok()
    .and_then(|r| r.body().deserialize::<bool>().ok())
    .unwrap_or(false)
}

/// Отправляет системное уведомление без текста речи (FR-04).
pub fn send_desktop_notification(summary: &str, body: &str) -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else {
        return false;
    };
    let hints: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
    let actions: Vec<&str> = Vec::new();
    conn.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "Dictor", 0_u32, "dictor", summary, body, actions, hints, 4000_i32,
        ),
    )
    .is_ok()
}

pub(crate) fn copy_from_window(text: &str) -> Result<(), String> {
    use gtk4::prelude::DisplayExt;
    let display = gtk4::gdk::Display::default().ok_or("Нет графической сессии")?;
    display.clipboard().set_text(text);
    Ok(())
}

pub fn run_linux_application(
    engine: AsrEngine,
    instance_guard: &SingleInstanceGuard,
    initial_cmd: Option<IpcCommand>,
) -> Result<(), String> {
    gtk4::init().map_err(|e| format!("Не удалось инициализировать GTK4: {e}"))?;
    glib::set_prgname(Some(APP_ID));
    glib::set_application_name("Диктор");
    let _ = apply_theme_if_changed(true);

    let mut coordinator = AppCoordinator::new_linux(engine)?;
    coordinator.on_startup();
    if let Some(cmd) = initial_cmd {
        let reply = coordinator.handle_ipc_command(cmd);
        if reply != IpcReply::Ok {
            return Err(reply.as_wire().to_owned());
        }
    }

    COORDINATOR.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(coordinator));
    });

    instance_guard.set_command_handler(Arc::new(|cmd| {
        let (tx, rx) = mpsc::channel::<IpcReply>();
        let deadline = Instant::now() + Duration::from_millis(1500);
        glib::idle_add_once(move || {
            if Instant::now() >= deadline {
                let _ = tx.send(IpcReply::Busy);
                return;
            }
            let (reply, starting) = COORDINATOR.with(|slot| {
                if let Ok(mut guard) = slot.try_borrow_mut()
                    && let Some(app) = guard.as_mut()
                {
                    let reply = app.handle_ipc_command(cmd);
                    let starting = reply == IpcReply::Ok
                        && matches!(cmd, IpcCommand::Start | IpcCommand::Toggle)
                        && app.capture_readiness().is_none();
                    (reply, starting.then(|| app.capture_session()))
                } else {
                    (IpcReply::Busy, None)
                }
            });
            let Some(session) = starting else {
                let _ = tx.send(reply);
                return;
            };
            // AudioCaptureHandle::start only starts the worker. Await the actual stream
            // without blocking GTK, and never leave a timed-out start recording in secret.
            glib::timeout_add_local(Duration::from_millis(25), move || {
                let status = COORDINATOR.with(|slot| {
                    let mut guard = slot.try_borrow_mut().ok()?;
                    let app = guard.as_mut()?;
                    if app.capture_session() != session || app.capture_readiness() == Some(false) {
                        return Some(false);
                    }
                    if Instant::now() >= deadline {
                        app.handle_ipc_command(IpcCommand::Cancel);
                        Some(false)
                    } else {
                        app.capture_readiness()
                    }
                });
                if let Some(ready) = status {
                    let _ = tx.send(if ready {
                        IpcReply::Ok
                    } else {
                        IpcReply::Denied
                    });
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        });
        rx.recv_timeout(Duration::from_millis(1800))
            .unwrap_or(IpcReply::Busy)
    }));

    let main_loop = glib::MainLoop::new(None, false);
    MAIN_LOOP.with(|slot| {
        *slot.borrow_mut() = Some(main_loop.clone());
    });

    let mut ticks = 0_u32;
    glib::timeout_add_local(Duration::from_millis(33), move || {
        if SHOULD_QUIT.with(|q| q.get()) {
            return glib::ControlFlow::Break;
        }
        ticks = ticks.wrapping_add(1);
        let check_env = ticks.is_multiple_of(45);
        COORDINATOR.with(|slot| {
            if let Ok(mut guard) = slot.try_borrow_mut()
                && let Some(app) = guard.as_mut()
            {
                app.on_tick_linux(check_env);
            }
        });
        glib::ControlFlow::Continue
    });

    glib::idle_add_local_once(crate::update::apply::signal_linux_ready);
    main_loop.run();

    MAIN_LOOP.with(|slot| {
        *slot.borrow_mut() = None;
    });
    COORDINATOR.with(|slot| {
        *slot.borrow_mut() = None;
    });
    Ok(())
}
