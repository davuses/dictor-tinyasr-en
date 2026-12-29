use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void};
use std::rc::Rc;
use std::sync::OnceLock;

use gtk4::cairo;
use gtk4::prelude::*;

use crate::hotkey::linux::{has_x11_display, is_session_wayland};
use crate::ui::linux::{notifications_available, send_desktop_notification};
use crate::ui::theme::OverlayWaveState;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverlayPhase {
    Hidden,
    Starting,
    Listening,
    Finalizing,
    Notice(String),
    Error(String),
}

#[derive(Clone, Debug)]
pub struct OverlayModel {
    pub phase: OverlayPhase,
    pub level_rms: f32,
    pub live_text: String,
    pub show_live_text: bool,
}

impl Default for OverlayModel {
    fn default() -> Self {
        Self {
            phase: OverlayPhase::Hidden,
            level_rms: 0.0,
            live_text: String::new(),
            show_live_text: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayBackend {
    LayerShell,
    X11Popup,
    NotificationOnly,
    Unavailable,
}

/// Чистый выбор механизма панели по фактическим возможностям окружения (FR-04).
pub fn select_overlay_backend(
    has_layer_shell: bool,
    has_x11: bool,
    has_notifications: bool,
) -> OverlayBackend {
    if has_layer_shell {
        OverlayBackend::LayerShell
    } else if has_x11 {
        OverlayBackend::X11Popup
    } else if has_notifications {
        OverlayBackend::NotificationOnly
    } else {
        OverlayBackend::Unavailable
    }
}

/// Возвращает размеры компактной или полной мини-панели.
pub fn overlay_size(model: &OverlayModel) -> (i32, i32) {
    let compact = !model.show_live_text
        && !matches!(
            model.phase,
            OverlayPhase::Notice(_) | OverlayPhase::Error(_)
        );
    if compact { (210, 48) } else { (520, 74) }
}

/// Динамическая загрузка `libgtk4-layer-shell.so.0` (отсутствует в штатных репо Ubuntu 22.04/24.04).
struct LayerShellApi {
    is_supported: unsafe extern "C" fn() -> c_int,
    init_for_window: unsafe extern "C" fn(*mut c_void),
    set_layer: unsafe extern "C" fn(*mut c_void, c_int),
    set_anchor: unsafe extern "C" fn(*mut c_void, c_int, c_int),
    set_margin: unsafe extern "C" fn(*mut c_void, c_int, c_int),
    set_keyboard_mode: unsafe extern "C" fn(*mut c_void, c_int),
    set_namespace: unsafe extern "C" fn(*mut c_void, *const c_char),
}

unsafe impl Send for LayerShellApi {}
unsafe impl Sync for LayerShellApi {}

const LAYER_OVERLAY: c_int = 3;
const EDGE_BOTTOM: c_int = 3;
const KEYBOARD_MODE_NONE: c_int = 0;

static LAYER_SHELL_API: OnceLock<Option<LayerShellApi>> = OnceLock::new();

/// gtk4-layer-shell interposes libwayland symbols; dlopen after GTK is too late.
/// Re-exec once before creating threads, IPC sockets or handling an update.
///
/// # Safety
/// Only call at process startup, before starting threads or reading the environment concurrently.
pub unsafe fn prepare_layer_shell() {
    use std::{env, os::unix::process::CommandExt, process::Command};
    const LIB: &str = "libgtk4-layer-shell.so.0";
    const MARKER: &str = "DICTOR_LAYER_PRELOADED";
    if env::var_os(MARKER).is_some() {
        // SAFETY: called only at the very start of main, before starting any threads.
        // Do not propagate our preload to pkexec, the updater or unrelated processes.
        unsafe {
            env::remove_var(MARKER);
            if let Some(value) = env::var_os("LD_PRELOAD") {
                use std::os::unix::ffi::OsStrExt;
                if value == LIB {
                    env::remove_var("LD_PRELOAD");
                } else if let Some(rest) =
                    value.as_bytes().strip_prefix(b"libgtk4-layer-shell.so.0:")
                {
                    env::set_var("LD_PRELOAD", std::ffi::OsStr::from_bytes(rest));
                }
            }
        }
        return;
    }
    if !is_session_wayland()
        || env::var_os("WAYLAND_DISPLAY").is_none()
        || env::args_os()
            .nth(1)
            .is_some_and(|a| a == "--apply-update" || a == "--stop" || a == "--cancel")
    {
        return;
    }
    let Ok(exe) = env::current_exe() else { return };
    // Probe only the versioned SONAME which we will actually preload.
    let handle = unsafe {
        libc::dlopen(
            c"libgtk4-layer-shell.so.0".as_ptr(),
            libc::RTLD_NOW | libc::RTLD_LOCAL,
        )
    };
    if handle.is_null() {
        return;
    }
    unsafe {
        libc::dlclose(handle);
    }
    let mut preload = std::ffi::OsString::from(LIB);
    if let Some(previous) = env::var_os("LD_PRELOAD").filter(|s| !s.is_empty()) {
        preload.push(":");
        preload.push(previous);
    }
    let _ = Command::new(exe)
        .args(env::args_os().skip(1))
        .env("LD_PRELOAD", preload)
        .env(MARKER, "1")
        .exec();
}

fn load_layer_shell() -> Option<&'static LayerShellApi> {
    LAYER_SHELL_API
        .get_or_init(|| unsafe {
            let candidates = [c"libgtk4-layer-shell.so.0", c"libgtk4-layer-shell.so"];
            let mut handle = std::ptr::null_mut();
            for name in candidates {
                handle = libc::dlopen(name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
                if !handle.is_null() {
                    break;
                }
            }
            if handle.is_null() {
                return None;
            }
            macro_rules! sym {
                ($name:expr, $ty:ty) => {{
                    let p = libc::dlsym(handle, $name.as_ptr());
                    if p.is_null() {
                        return None;
                    }
                    std::mem::transmute::<*mut c_void, $ty>(p)
                }};
            }
            let api = LayerShellApi {
                is_supported: sym!(c"gtk_layer_is_supported", unsafe extern "C" fn() -> c_int),
                init_for_window: sym!(
                    c"gtk_layer_init_for_window",
                    unsafe extern "C" fn(*mut c_void)
                ),
                set_layer: sym!(
                    c"gtk_layer_set_layer",
                    unsafe extern "C" fn(*mut c_void, c_int)
                ),
                set_anchor: sym!(
                    c"gtk_layer_set_anchor",
                    unsafe extern "C" fn(*mut c_void, c_int, c_int)
                ),
                set_margin: sym!(
                    c"gtk_layer_set_margin",
                    unsafe extern "C" fn(*mut c_void, c_int, c_int)
                ),
                set_keyboard_mode: sym!(
                    c"gtk_layer_set_keyboard_mode",
                    unsafe extern "C" fn(*mut c_void, c_int)
                ),
                set_namespace: sym!(
                    c"gtk_layer_set_namespace",
                    unsafe extern "C" fn(*mut c_void, *const c_char)
                ),
            };
            Some(api)
        })
        .as_ref()
}

fn draw_pill_cairo(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    model: &OverlayModel,
    wave: &OverlayWaveState,
) {
    cr.set_operator(cairo::Operator::Clear);
    let _ = cr.paint();
    cr.set_operator(cairo::Operator::Over);

    let (br, bg, bb, ba) = match model.phase {
        OverlayPhase::Error(_) => (0.24, 0.08, 0.09, 0.94),
        _ => (0.09, 0.10, 0.13, 0.94),
    };
    let (sr, sg, sb, sa) = match model.phase {
        OverlayPhase::Listening => (0.20, 0.78, 0.62, 0.80),
        OverlayPhase::Starting | OverlayPhase::Finalizing | OverlayPhase::Notice(_) => {
            (0.40, 0.65, 0.98, 0.80)
        }
        OverlayPhase::Error(_) => (0.90, 0.35, 0.35, 0.90),
        OverlayPhase::Hidden => (br, bg, bb, 0.0),
    };

    let x = 1.5;
    let y = 1.5;
    let rw = (w - 3.0).max(10.0);
    let rh = (h - 3.0).max(10.0);
    let r = (rh * 0.45).min(rw * 0.5);

    let pill_path = || {
        cr.new_sub_path();
        cr.arc(x + rw - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
        cr.arc(x + rw - r, y + rh - r, r, 0.0, std::f64::consts::FRAC_PI_2);
        cr.arc(
            x + r,
            y + rh - r,
            r,
            std::f64::consts::FRAC_PI_2,
            std::f64::consts::PI,
        );
        cr.arc(
            x + r,
            y + r,
            r,
            std::f64::consts::PI,
            3.0 * std::f64::consts::FRAC_PI_2,
        );
        cr.close_path();
    };

    pill_path();
    cr.set_source_rgba(br, bg, bb, ba);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(sr, sg, sb, sa);
    cr.set_line_width(1.4);
    let _ = cr.stroke();

    // 7-полосная волна микрофона слева.
    let wave_x0 = 20.0;
    let wave_cy = h / 2.0;
    let max_bar_h = (h - 24.0).max(10.0);
    cr.set_source_rgba(0.25, 0.86, 0.68, 0.96);
    for (idx, &lvl) in wave.bars.iter().enumerate() {
        let bh = (5.0 + max_bar_h * lvl as f64).clamp(5.0, max_bar_h);
        let bx = wave_x0 + (idx as f64) * 6.0;
        let by = wave_cy - bh / 2.0;
        cr.rectangle(bx, by, 3.0, bh);
    }
    let _ = cr.fill();

    let (text, dimmed) = match &model.phase {
        OverlayPhase::Hidden => ("", false),
        OverlayPhase::Starting => ("Запуск микрофона…", true),
        OverlayPhase::Finalizing => ("Распознаю…", true),
        OverlayPhase::Notice(msg) | OverlayPhase::Error(msg) => (msg.as_str(), false),
        OverlayPhase::Listening => {
            if !model.show_live_text {
                ("Запись…", true)
            } else if model.live_text.trim().is_empty() {
                ("Говорите… (Esc — отмена)", true)
            } else {
                (model.live_text.trim(), false)
            }
        }
    };

    if !text.is_empty() {
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(14.0);
        if dimmed {
            cr.set_source_rgba(0.72, 0.76, 0.84, 0.95);
        } else {
            cr.set_source_rgba(0.95, 0.96, 0.98, 1.0);
        }
        let max_chars = if w < 260.0 { 16 } else { 58 };
        let clipped: String = if text.chars().count() > max_chars {
            let tail: String = text
                .chars()
                .rev()
                .take(max_chars.saturating_sub(1))
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            format!("…{tail}")
        } else {
            text.to_string()
        };
        cr.move_to(74.0, h / 2.0 + 5.0);
        let _ = cr.show_text(&clipped);
    }
}

struct X11OverlaySurface {
    conn: x11rb::rust_connection::RustConnection,
    win: u32,
    gc: u32,
    width: u16,
    height: u16,
    screen_w: i16,
    screen_h: i16,
    visible: bool,
}

impl X11OverlaySurface {
    fn create() -> Option<Self> {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{
            AtomEnum, ConnectionExt as _, CreateGCAux, CreateWindowAux, PropMode, WindowClass,
        };
        use x11rb::rust_connection::RustConnection;
        use x11rb::wrapper::ConnectionExt as _;

        let (conn, screen_num) = RustConnection::connect(None).ok()?;
        let screen = conn.setup().roots[screen_num].clone();
        let win = conn.generate_id().ok()?;
        let gc = conn.generate_id().ok()?;
        let w = 520_u16;
        let h = 74_u16;
        let x = ((screen.width_in_pixels as i32 - w as i32) / 2).max(0) as i16;
        let y = (screen.height_in_pixels as i32 - h as i32 - 22).max(0) as i16;

        conn.create_window(
            screen.root_depth,
            win,
            screen.root,
            x,
            y,
            w,
            h,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &CreateWindowAux::new().override_redirect(1),
        )
        .ok()?;
        conn.create_gc(gc, win, &CreateGCAux::new()).ok()?;

        let intern = |name: &str| {
            conn.intern_atom(false, name.as_bytes())
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|r| r.atom)
        };
        if let (Some(wm_type), Some(notif)) = (
            intern("_NET_WM_WINDOW_TYPE"),
            intern("_NET_WM_WINDOW_TYPE_NOTIFICATION"),
        ) {
            let _ =
                conn.change_property32(PropMode::REPLACE, win, wm_type, AtomEnum::ATOM, &[notif]);
        }
        if let Some(wm_state) = intern("_NET_WM_STATE") {
            let states: Vec<u32> = [
                "_NET_WM_STATE_ABOVE",
                "_NET_WM_STATE_STICKY",
                "_NET_WM_STATE_SKIP_TASKBAR",
                "_NET_WM_STATE_SKIP_PAGER",
            ]
            .into_iter()
            .filter_map(intern)
            .collect();
            if !states.is_empty() {
                let _ = conn.change_property32(
                    PropMode::REPLACE,
                    win,
                    wm_state,
                    AtomEnum::ATOM,
                    &states,
                );
            }
        }
        let _ = conn.flush();

        Some(Self {
            conn,
            win,
            gc,
            width: w,
            height: h,
            screen_w: screen.width_in_pixels as i16,
            screen_h: screen.height_in_pixels as i16,
            visible: false,
        })
    }

    fn update(&mut self, model: &OverlayModel, wave: &OverlayWaveState) {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{
            ConfigureWindowAux, ConnectionExt as _, ImageFormat, StackMode,
        };

        let (tw, th) = overlay_size(model);
        let tw_u16 = tw as u16;
        let th_u16 = th as u16;
        if self.width != tw_u16 || self.height != th_u16 {
            self.width = tw_u16;
            self.height = th_u16;
            let x = ((self.screen_w as i32 - tw) / 2).max(0);
            let y = (self.screen_h as i32 - th - 22).max(0);
            let _ = self.conn.configure_window(
                self.win,
                &ConfigureWindowAux::new()
                    .x(x)
                    .y(y)
                    .width(tw as u32)
                    .height(th as u32)
                    .stack_mode(StackMode::ABOVE),
            );
        }

        if let Ok(mut surface) = cairo::ImageSurface::create(cairo::Format::ARgb32, tw, th) {
            if let Ok(cr) = cairo::Context::new(&surface) {
                draw_pill_cairo(&cr, tw as f64, th as f64, model, wave);
            }
            surface.flush();
            if let Ok(data) = surface.data() {
                let _ = self.conn.put_image(
                    ImageFormat::Z_PIXMAP,
                    self.win,
                    self.gc,
                    tw_u16,
                    th_u16,
                    0,
                    0,
                    0,
                    24,
                    &data,
                );
            }
        }

        if !self.visible {
            let _ = self.conn.map_window(self.win);
            self.visible = true;
        }
        let _ = self.conn.flush();
    }

    fn hide(&mut self) {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::ConnectionExt as _;
        if self.visible {
            let _ = self.conn.unmap_window(self.win);
            let _ = self.conn.flush();
            self.visible = false;
        }
    }
}

impl Drop for X11OverlaySurface {
    fn drop(&mut self) {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::ConnectionExt as _;
        let _ = self.conn.destroy_window(self.win);
        let _ = self.conn.flush();
    }
}

struct RenderState {
    model: OverlayModel,
    wave: OverlayWaveState,
}

pub struct OverlayWindow {
    backend: OverlayBackend,
    gtk_window: Option<gtk4::Window>,
    draw_area: Option<gtk4::DrawingArea>,
    state: Rc<RefCell<RenderState>>,
    x11: Option<X11OverlaySurface>,
    last_notif_phase: Option<OverlayPhase>,
}

impl OverlayWindow {
    pub fn create() -> Result<Self, String> {
        let state = Rc::new(RefCell::new(RenderState {
            model: OverlayModel::default(),
            wave: OverlayWaveState::default(),
        }));

        let layer_api = if is_session_wayland() {
            load_layer_shell().filter(|api| unsafe { (api.is_supported)() != 0 })
        } else {
            None
        };

        if let Some(api) = layer_api {
            let win = gtk4::Window::new();
            win.set_decorated(false);
            win.set_resizable(false);
            win.set_focusable(false);
            win.set_can_focus(false);
            win.set_default_size(520, 74);

            let raw_win = win.as_ptr().cast::<c_void>();
            unsafe {
                (api.init_for_window)(raw_win);
                (api.set_layer)(raw_win, LAYER_OVERLAY);
                (api.set_anchor)(raw_win, EDGE_BOTTOM, 1);
                (api.set_margin)(raw_win, EDGE_BOTTOM, 22);
                (api.set_keyboard_mode)(raw_win, KEYBOARD_MODE_NONE);
                let ns = c"dictor-overlay";
                (api.set_namespace)(raw_win, ns.as_ptr());
            }

            let area = gtk4::DrawingArea::new();
            area.set_content_width(520);
            area.set_content_height(74);
            let st_draw = state.clone();
            area.set_draw_func(move |_area, cr, w, h| {
                let st = st_draw.borrow();
                draw_pill_cairo(cr, w as f64, h as f64, &st.model, &st.wave);
            });
            win.set_child(Some(&area));
            return Ok(Self {
                backend: OverlayBackend::LayerShell,
                gtk_window: Some(win),
                draw_area: Some(area),
                state,
                x11: None,
                last_notif_phase: None,
            });
        }

        let x11_surface = if has_x11_display() {
            X11OverlaySurface::create()
        } else {
            None
        };
        let has_notif = notifications_available();
        let backend = select_overlay_backend(false, x11_surface.is_some(), has_notif);

        Ok(Self {
            backend,
            gtk_window: None,
            draw_area: None,
            state,
            x11: x11_surface,
            last_notif_phase: None,
        })
    }

    pub fn backend(&self) -> OverlayBackend {
        self.backend
    }

    pub fn has_visual_indicator(&self) -> bool {
        self.backend != OverlayBackend::Unavailable
    }

    pub fn update(&mut self, model: OverlayModel) {
        if model.phase == OverlayPhase::Hidden {
            self.hide();
            return;
        }
        {
            let mut st = self.state.borrow_mut();
            if model.phase == OverlayPhase::Listening {
                st.wave.step(model.level_rms);
            } else {
                st.wave.reset();
            }
            st.model = model.clone();
        }

        match self.backend {
            OverlayBackend::LayerShell => {
                let (w, h) = overlay_size(&model);
                if let (Some(win), Some(area)) = (&self.gtk_window, &self.draw_area) {
                    win.set_default_size(w, h);
                    area.set_content_width(w);
                    area.set_content_height(h);
                    area.queue_draw();
                    win.set_visible(true);
                }
            }
            OverlayBackend::X11Popup => {
                if let Some(x11) = self.x11.as_mut() {
                    let st = self.state.borrow();
                    x11.update(&st.model, &st.wave);
                }
            }
            OverlayBackend::NotificationOnly => {
                // Строго без текста распознанной речи в уведомлениях (FR-04).
                let phase_key = match &model.phase {
                    OverlayPhase::Listening => OverlayPhase::Listening,
                    other => other.clone(),
                };
                if self.last_notif_phase.as_ref() != Some(&phase_key) {
                    let (title, body) = match &model.phase {
                        OverlayPhase::Starting => ("Диктор", "Запуск микрофона…"),
                        OverlayPhase::Listening => ("Диктор", "Идёт запись речи…"),
                        OverlayPhase::Finalizing => ("Диктор", "Распознавание…"),
                        OverlayPhase::Notice(msg) => ("Диктор", msg.as_str()),
                        OverlayPhase::Error(msg) => ("Диктор — Ошибка", msg.as_str()),
                        OverlayPhase::Hidden => ("", ""),
                    };
                    if !title.is_empty() && !send_desktop_notification(title, body) {
                        self.backend = OverlayBackend::Unavailable;
                    }
                    self.last_notif_phase = Some(phase_key);
                }
            }
            OverlayBackend::Unavailable => {}
        }
    }

    pub fn hide(&mut self) {
        self.state.borrow_mut().model.phase = OverlayPhase::Hidden;
        self.last_notif_phase = None;
        if let Some(win) = &self.gtk_window {
            win.set_visible(false);
        }
        if let Some(x11) = self.x11.as_mut() {
            x11.hide();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_backend_selection_order() {
        assert_eq!(
            select_overlay_backend(true, true, true),
            OverlayBackend::LayerShell
        );
        assert_eq!(
            select_overlay_backend(false, true, true),
            OverlayBackend::X11Popup
        );
        assert_eq!(
            select_overlay_backend(false, false, true),
            OverlayBackend::NotificationOnly
        );
        assert_eq!(
            select_overlay_backend(false, false, false),
            OverlayBackend::Unavailable
        );
    }

    #[test]
    fn overlay_compact_size_matches_theme_contract() {
        let compact = OverlayModel {
            phase: OverlayPhase::Listening,
            show_live_text: false,
            ..Default::default()
        };
        assert_eq!(overlay_size(&compact), (210, 48));

        let full = OverlayModel {
            phase: OverlayPhase::Listening,
            show_live_text: true,
            ..Default::default()
        };
        assert_eq!(overlay_size(&full), (520, 74));

        let error = OverlayModel {
            phase: OverlayPhase::Error("fail".into()),
            show_live_text: false,
            ..Default::default()
        };
        assert_eq!(overlay_size(&error), (520, 74));
    }
}
