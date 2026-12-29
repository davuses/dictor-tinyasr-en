use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::PasteOutcome;
use crate::hotkey::linux::{
    VIRTUAL_KEYBOARD_NAME, any_modifier_pressed, is_session_wayland, set_injected_guard,
};
use crate::storage::logger::{LogLevel, log_event};

const MAX_SNAPSHOT_BYTES: usize = 32 * 1024 * 1024;
const MODIFIER_WAIT_LIMIT: Duration = Duration::from_millis(750);
const SELECTION_READ_TIMEOUT: Duration = Duration::from_secs(2);
const X11_OWNER_POLL_TIMEOUT: Duration = Duration::from_millis(500);

const TRANSFERABLE_MIMES: &[&str] = &[
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
    "STRING",
    "text/html",
    "text/rtf",
    "application/rtf",
    "image/png",
    "text/uri-list",
    "x-special/gnome-copied-files",
];

const IGNORED_MIME_PREFIXES: &[&str] = &[
    "x-kde-passwordManagerHint",
    "application/x-qt-windows-mime",
    "TARGETS",
    "MULTIPLE",
    "TIMESTAMP",
    "SAVE_TARGETS",
    "DELETE",
];

const KNOWN_TERMINAL_CLASSES: &[&str] = &[
    "gnome-terminal",
    "gnome-terminal-server",
    "kgx",
    "ptyxis",
    "konsole",
    "kitty",
    "alacritty",
    "wezterm",
    "xterm",
    "uxterm",
    "terminator",
    "tilix",
    "foot",
    "xfce4-terminal",
    "mate-terminal",
    "st-256color",
    "urxvt",
];

pub type WindowTarget = u64;

/// Снимок переносимых MIME-форматов буфера обмена в памяти (очищается после попытки вставки).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipboardSnapshot {
    pub items: BTreeMap<String, Vec<u8>>,
    pub total_bytes: usize,
}

impl ClipboardSnapshot {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Фактические возможности доставки текста на текущем окружении.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipboardCaps {
    pub is_wayland: bool,
    pub can_read_clipboard: bool,
    pub can_write_clipboard: bool,
    pub can_inject_ctrl_v: bool,
    pub can_track_target: bool,
    pub target_is_terminal: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryPlan {
    SkipEmpty,
    AutoPasteAndRestore,
    AutoPasteNoRestore,
    CopyManualOnly(&'static str),
    ManualCopyNeeded(&'static str),
}

/// Чистый планировщик вставки по фактическим способностям (без предположений по имени DE).
pub fn plan_delivery(caps: ClipboardCaps, target_stable: bool, text_empty: bool) -> DeliveryPlan {
    if text_empty {
        return DeliveryPlan::SkipEmpty;
    }
    if !caps.can_write_clipboard {
        return DeliveryPlan::ManualCopyNeeded("Не скопировано — нажмите «Копировать».");
    }
    if !caps.can_inject_ctrl_v {
        return DeliveryPlan::CopyManualOnly("Скопировано — вставьте вручную (Ctrl+V).");
    }
    if caps.target_is_terminal {
        return DeliveryPlan::CopyManualOnly(
            "Скопировано — вставьте вручную (в терминале обычно Ctrl+Shift+V).",
        );
    }
    if caps.can_track_target && !target_stable {
        return DeliveryPlan::CopyManualOnly(
            "Окно сменилось. Скопировано — вставьте вручную (Ctrl+V).",
        );
    }
    if !caps.can_track_target {
        return DeliveryPlan::CopyManualOnly("Скопировано — вставьте вручную (Ctrl+V).");
    }
    if caps.can_read_clipboard {
        DeliveryPlan::AutoPasteAndRestore
    } else {
        DeliveryPlan::AutoPasteNoRestore
    }
}

/// Автомат владения буфером (`Delivery.owner` по data-model.md).
#[derive(Clone, Debug)]
pub struct DeliveryOwnerState {
    pub initial_owner: Option<u64>,
    pub snapshot: Option<ClipboardSnapshot>,
    pub published: bool,
    pub external_change: bool,
}

impl DeliveryOwnerState {
    pub fn new(initial_owner: Option<u64>, snapshot: Option<ClipboardSnapshot>) -> Self {
        Self {
            initial_owner,
            snapshot,
            published: false,
            external_change: false,
        }
    }

    pub fn should_publish(&self, current_owner: Option<u64>) -> bool {
        !self.external_change && current_owner == self.initial_owner
    }

    pub fn mark_published(&mut self) {
        self.published = true;
    }

    pub fn on_external_owner_change(&mut self) {
        self.external_change = true;
    }

    pub fn should_restore(&self, still_owner: bool) -> bool {
        self.published && !self.external_change && still_owner && self.snapshot.is_some()
    }
}

pub fn is_terminal_class(wm_class: &str) -> bool {
    let lower = wm_class.to_ascii_lowercase();
    KNOWN_TERMINAL_CLASSES
        .iter()
        .any(|t| lower.split('\0').any(|part| part.trim() == *t))
}

pub fn is_transferable_mime(mime: &str) -> bool {
    if IGNORED_MIME_PREFIXES
        .iter()
        .any(|prefix| mime.eq_ignore_ascii_case(prefix))
    {
        return false;
    }
    TRANSFERABLE_MIMES.contains(&mime) || mime.starts_with("text/") || mime.starts_with("image/")
}

static LAST_OWNER_STOP: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

fn stop_previous_owner() {
    if let Ok(mut guard) = LAST_OWNER_STOP.lock()
        && let Some(flag) = guard.take()
    {
        flag.store(true, Ordering::Release);
    }
}

fn register_owner_stop(flag: Arc<AtomicBool>) {
    if let Ok(mut guard) = LAST_OWNER_STOP.lock()
        && let Some(prev) = guard.replace(flag)
    {
        prev.store(true, Ordering::Release);
    }
}

pub fn current_target() -> Option<WindowTarget> {
    if is_session_wayland() {
        // На Wayland XWayland `_NET_ACTIVE_WINDOW` не отражает нативное Wayland-окно.
        return None;
    }
    x11_backend::active_window()
}

pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let mut items = BTreeMap::new();
    items.insert(
        "text/plain;charset=utf-8".to_string(),
        text.as_bytes().to_vec(),
    );
    items.insert("UTF8_STRING".to_string(), text.as_bytes().to_vec());
    let snap = ClipboardSnapshot {
        total_bytes: text.len() * 2,
        items,
    };

    if is_session_wayland() {
        if wayland_dc_backend::is_supported() {
            stop_previous_owner();
            let stop = Arc::new(AtomicBool::new(false));
            register_owner_stop(stop.clone());
            let changed = Arc::new(AtomicBool::new(false));
            if wayland_dc_backend::serve_snapshot_background(snap.clone(), stop, Some(changed))
                .is_ok()
            {
                return Ok(());
            }
        }
        if x11_backend::is_available() {
            stop_previous_owner();
            let stop = Arc::new(AtomicBool::new(false));
            register_owner_stop(stop.clone());
            return x11_backend::serve_snapshot_background(snap, stop, None, None).map(|_| ());
        }
        return Err("Буфер обмена недоступен в текущей сессии без фокуса".into());
    }

    stop_previous_owner();
    let stop = Arc::new(AtomicBool::new(false));
    register_owner_stop(stop.clone());
    x11_backend::serve_snapshot_background(snap, stop, None, None).map(|_| ())
}

fn wait_modifiers_released() -> bool {
    let deadline = Instant::now() + MODIFIER_WAIT_LIMIT;
    while Instant::now() < deadline {
        if !any_modifier_pressed() {
            return true;
        }
        thread::sleep(Duration::from_millis(15));
    }
    false
}

pub fn paste_text_and_restore(text: &str, target: WindowTarget) -> PasteOutcome {
    if text.trim().is_empty() {
        return PasteOutcome::EmptySkipped;
    }

    if crate::hotkey::linux::session_locked() {
        return PasteOutcome::Failed("Сеанс заблокирован. Скопируйте фразу вручную.".into());
    }
    let is_wayland = is_session_wayland();
    let has_dc = is_wayland && wayland_dc_backend::is_supported();
    let has_x11 = x11_backend::is_available();
    let target_is_terminal = if !is_wayland && has_x11 && target != 0 {
        x11_backend::window_class(target).is_some_and(|c| is_terminal_class(&c))
    } else {
        false
    };
    let can_inject = if is_wayland {
        uinput_backend::is_writable()
    } else {
        has_x11 && x11_backend::xtest_available()
    };

    let caps = ClipboardCaps {
        is_wayland,
        can_read_clipboard: has_dc || has_x11,
        can_write_clipboard: has_dc || has_x11,
        can_inject_ctrl_v: can_inject,
        can_track_target: !is_wayland && has_x11 && target != 0,
        target_is_terminal,
    };

    let target_stable = if caps.can_track_target {
        x11_backend::active_window() == Some(target)
    } else {
        true
    };

    let plan = plan_delivery(caps, target_stable, text.trim().is_empty());
    match plan {
        DeliveryPlan::SkipEmpty => return PasteOutcome::EmptySkipped,
        DeliveryPlan::ManualCopyNeeded(msg) => return PasteOutcome::Failed(msg.into()),
        DeliveryPlan::CopyManualOnly(msg) => {
            return match copy_text_to_clipboard(text) {
                Ok(()) => PasteOutcome::CopiedManual(msg.into()),
                Err(_) => PasteOutcome::Failed("Не скопировано — нажмите «Копировать».".into()),
            };
        }
        DeliveryPlan::AutoPasteAndRestore | DeliveryPlan::AutoPasteNoRestore => {}
    }

    // 1. Чтение снимка текущего буфера и проверка смены владельца.
    let (initial_owner, snapshot) = if has_dc {
        (Some(0), wayland_dc_backend::read_snapshot().ok())
    } else if has_x11 {
        let owner = x11_backend::clipboard_owner().map(|w| w as u64);
        let snap = x11_backend::read_snapshot().ok();
        (owner, snap)
    } else {
        (None, None)
    };
    if snapshot.is_none() {
        return PasteOutcome::Failed(
            "Не удалось сохранить буфер. Скопируйте фразу вручную.".into(),
        );
    }
    let mut owner_state = DeliveryOwnerState::new(initial_owner, snapshot);

    // 2. Перепроверяем владельца перед публикацией, чтобы не перезаписать чужое копирование.
    if has_x11 && !has_dc {
        let now_owner = x11_backend::clipboard_owner().map(|w| w as u64);
        if !owner_state.should_publish(now_owner) {
            return PasteOutcome::Failed(
                "Буфер обмена изменился. Нажмите «Копировать», чтобы получить фразу.".into(),
            );
        }
    }

    let mut text_items = BTreeMap::new();
    text_items.insert(
        "text/plain;charset=utf-8".to_string(),
        text.as_bytes().to_vec(),
    );
    text_items.insert("UTF8_STRING".to_string(), text.as_bytes().to_vec());
    let text_snap = ClipboardSnapshot {
        total_bytes: text.len() * 2,
        items: text_items,
    };

    let owner_stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let owner = match x11_backend::serve_snapshot_background(
        text_snap,
        owner_stop.clone(),
        Some(initial_owner.unwrap_or_default() as u32),
        Some(tx),
    ) {
        Ok(win) => win,
        Err(_) => return PasteOutcome::Failed("Не скопировано — нажмите «Копировать».".into()),
    };
    register_owner_stop(owner_stop.clone());
    owner_state.mark_published();

    // Recheck ownership after waiting: another application may have copied new data.
    let released = wait_modifiers_released();
    if x11_backend::clipboard_owner() != Some(owner) {
        return PasteOutcome::Failed("Буфер изменился. Скопируйте фразу вручную.".into());
    }
    if !released
        || x11_backend::active_window() != Some(target)
        || crate::hotkey::linux::session_locked()
    {
        return PasteOutcome::CopiedManual("Скопировано — вставьте вручную (Ctrl+V).".into());
    }
    while rx.try_recv().is_ok() {}

    // 4. Отправляем ровно один Ctrl+V.
    set_injected_guard(true);
    let injected = if is_wayland {
        uinput_backend::send_ctrl_v()
    } else {
        x11_backend::send_ctrl_v(owner, target)
    };
    thread::sleep(Duration::from_millis(40));
    set_injected_guard(false);

    if let Err(err) = injected {
        log_event(
            LogLevel::Warn,
            "clipboard",
            format_args!("Ctrl+V injection failed: {err}"),
        );
        if x11_backend::clipboard_owner() != Some(owner) {
            return PasteOutcome::Failed("Буфер изменился. Скопируйте фразу вручную.".into());
        }
        return PasteOutcome::CopiedManual("Скопировано — вставьте вручную (Ctrl+V).".into());
    }

    // TARGETS queries do not confirm transfer of text. Never retry the keystroke.
    let read = rx.recv_timeout(SELECTION_READ_TIMEOUT).is_ok();
    if x11_backend::clipboard_owner() != Some(owner) {
        return PasteOutcome::SentClipboardChanged;
    }
    if !read {
        return PasteOutcome::SentRestoreFailed;
    }
    let Some(prev_snap) = owner_state.snapshot.take() else {
        return PasteOutcome::SentWithoutClipboard;
    };
    if prev_snap.is_empty() {
        owner_stop.store(true, Ordering::Release);
        return PasteOutcome::PastedRestored;
    }

    let restore_stop = Arc::new(AtomicBool::new(false));
    let restored =
        x11_backend::serve_snapshot_background(prev_snap, restore_stop.clone(), Some(owner), None);
    if restored.is_ok() {
        register_owner_stop(restore_stop);
        PasteOutcome::PastedRestored
    } else {
        PasteOutcome::SentRestoreFailed
    }
}

mod uinput_backend {
    use super::*;

    const EV_SYN: u16 = 0x00;
    const EV_KEY: u16 = 0x01;
    const SYN_REPORT: u16 = 0x00;
    const KEY_LEFTCTRL: u16 = 29;
    const KEY_V: u16 = 47;
    const BUS_USB: u16 = 0x03;

    const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
    const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
    const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
    const UI_DEV_CREATE: libc::c_ulong = 0x5501;
    const UI_DEV_DESTROY: libc::c_ulong = 0x5502;

    #[repr(C)]
    struct UinputSetup {
        id_bustype: u16,
        id_vendor: u16,
        id_product: u16,
        id_version: u16,
        name: [u8; 80],
        ff_effects_max: u32,
    }

    #[repr(C)]
    struct InputEvent {
        tv_sec: i64,
        tv_usec: i64,
        type_: u16,
        code: u16,
        value: i32,
    }

    pub fn is_writable() -> bool {
        OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open("/dev/uinput")
            .is_ok()
    }

    fn emit(file: &mut std::fs::File, type_: u16, code: u16, value: i32) -> Result<(), String> {
        let ev = InputEvent {
            tv_sec: 0,
            tv_usec: 0,
            type_,
            code,
            value,
        };
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&ev as *const InputEvent).cast::<u8>(),
                std::mem::size_of::<InputEvent>(),
            )
        };
        file.write_all(bytes)
            .map_err(|e| format!("uinput write failed: {e}"))
    }

    pub fn send_ctrl_v() -> Result<(), String> {
        let mut file = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open("/dev/uinput")
            .map_err(|e| format!("open /dev/uinput: {e}"))?;
        let fd = file.as_raw_fd();
        unsafe {
            if libc::ioctl(fd, UI_SET_EVBIT, EV_KEY as libc::c_int) < 0
                || libc::ioctl(fd, UI_SET_KEYBIT, KEY_LEFTCTRL as libc::c_int) < 0
                || libc::ioctl(fd, UI_SET_KEYBIT, KEY_V as libc::c_int) < 0
            {
                return Err("uinput ioctl capability setup failed".into());
            }
            let mut setup = UinputSetup {
                id_bustype: BUS_USB,
                id_vendor: 0x1d6b,
                id_product: 0x0104,
                id_version: 1,
                name: [0_u8; 80],
                ff_effects_max: 0,
            };
            let n = VIRTUAL_KEYBOARD_NAME.as_bytes();
            setup.name[..n.len().min(79)].copy_from_slice(&n[..n.len().min(79)]);
            if libc::ioctl(fd, UI_DEV_SETUP, &setup) < 0 || libc::ioctl(fd, UI_DEV_CREATE) < 0 {
                return Err("uinput device creation failed".into());
            }
        }
        thread::sleep(Duration::from_millis(80));
        let res = (|| {
            emit(&mut file, EV_KEY, KEY_LEFTCTRL, 1)?;
            emit(&mut file, EV_SYN, SYN_REPORT, 0)?;
            emit(&mut file, EV_KEY, KEY_V, 1)?;
            emit(&mut file, EV_SYN, SYN_REPORT, 0)?;
            thread::sleep(Duration::from_millis(12));
            emit(&mut file, EV_KEY, KEY_V, 0)?;
            emit(&mut file, EV_SYN, SYN_REPORT, 0)?;
            emit(&mut file, EV_KEY, KEY_LEFTCTRL, 0)?;
            emit(&mut file, EV_SYN, SYN_REPORT, 0)?;
            Ok(())
        })();
        thread::sleep(Duration::from_millis(20));
        unsafe {
            let _ = libc::ioctl(fd, UI_DEV_DESTROY);
        }
        res
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn uinput_setup_struct_matches_linux_abi() {
            assert_eq!(std::mem::size_of::<UinputSetup>(), 92);
        }
    }
}

mod wayland_dc_backend {
    use std::os::fd::{AsFd, OwnedFd};
    use std::sync::mpsc;

    use wayland_client::protocol::{wl_registry, wl_seat};
    use wayland_client::{Connection, Dispatch, QueueHandle, event_created_child};
    use wayland_protocols::ext::data_control::v1::client::{
        ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
        ext_data_control_manager_v1::ExtDataControlManagerV1,
        ext_data_control_offer_v1::{self, ExtDataControlOfferV1},
        ext_data_control_source_v1::{self, ExtDataControlSourceV1},
    };
    use wayland_protocols_wlr::data_control::v1::client::{
        zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
        zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
        zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
        zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
    };

    use super::*;

    enum Manager {
        Ext(ExtDataControlManagerV1),
        Wlr(ZwlrDataControlManagerV1),
    }

    #[derive(Default)]
    struct State {
        seat: Option<wl_seat::WlSeat>,
        ext_mgr: Option<ExtDataControlManagerV1>,
        wlr_mgr: Option<ZwlrDataControlManagerV1>,
        offer_mimes: Vec<String>,
        ext_offer: Option<ExtDataControlOfferV1>,
        wlr_offer: Option<ZwlrDataControlOfferV1>,
        serve_snap: Option<ClipboardSnapshot>,
        cancelled: Option<Arc<AtomicBool>>,
        got_offer: bool,
    }

    impl Dispatch<wl_registry::WlRegistry, ()> for State {
        fn event(
            state: &mut Self,
            reg: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global {
                name,
                interface,
                version,
            } = event
            {
                match interface.as_str() {
                    "wl_seat" if state.seat.is_none() => {
                        state.seat =
                            Some(reg.bind::<wl_seat::WlSeat, _, _>(name, version.min(2), qh, ()));
                    }
                    "ext_data_control_manager_v1" if state.ext_mgr.is_none() => {
                        state.ext_mgr = Some(reg.bind(name, version.min(1), qh, ()));
                    }
                    "zwlr_data_control_manager_v1" if state.wlr_mgr.is_none() => {
                        state.wlr_mgr = Some(reg.bind(name, version.min(2), qh, ()));
                    }
                    _ => {}
                }
            }
        }
    }

    impl Dispatch<wl_seat::WlSeat, ()> for State {
        fn event(
            _: &mut Self,
            _: &wl_seat::WlSeat,
            _: wl_seat::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
    impl Dispatch<ExtDataControlManagerV1, ()> for State {
        fn event(
            _: &mut Self,
            _: &ExtDataControlManagerV1,
            _: wayland_protocols::ext::data_control::v1::client::ext_data_control_manager_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
    impl Dispatch<ZwlrDataControlManagerV1, ()> for State {
        fn event(
            _: &mut Self,
            _: &ZwlrDataControlManagerV1,
            _: wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ExtDataControlDeviceV1, ()> for State {
        event_created_child!(State, ExtDataControlDeviceV1, [
            ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
        ]);
        fn event(
            state: &mut Self,
            _: &ExtDataControlDeviceV1,
            event: ext_data_control_device_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                ext_data_control_device_v1::Event::DataOffer { id } => {
                    state.offer_mimes.clear();
                    state.ext_offer = Some(id);
                }
                ext_data_control_device_v1::Event::Selection { id } => {
                    state.ext_offer = id;
                    state.got_offer = true;
                }
                _ => {}
            }
        }
    }

    impl Dispatch<ZwlrDataControlDeviceV1, ()> for State {
        event_created_child!(State, ZwlrDataControlDeviceV1, [
            zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
        ]);
        fn event(
            state: &mut Self,
            _: &ZwlrDataControlDeviceV1,
            event: zwlr_data_control_device_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                zwlr_data_control_device_v1::Event::DataOffer { id } => {
                    state.offer_mimes.clear();
                    state.wlr_offer = Some(id);
                }
                zwlr_data_control_device_v1::Event::Selection { id } => {
                    state.wlr_offer = id;
                    state.got_offer = true;
                }
                _ => {}
            }
        }
    }

    impl Dispatch<ExtDataControlOfferV1, ()> for State {
        fn event(
            state: &mut Self,
            _: &ExtDataControlOfferV1,
            event: ext_data_control_offer_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let ext_data_control_offer_v1::Event::Offer { mime_type } = event {
                state.offer_mimes.push(mime_type);
            }
        }
    }

    impl Dispatch<ZwlrDataControlOfferV1, ()> for State {
        fn event(
            state: &mut Self,
            _: &ZwlrDataControlOfferV1,
            event: zwlr_data_control_offer_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
                state.offer_mimes.push(mime_type);
            }
        }
    }

    fn write_fd_bytes(fd: OwnedFd, bytes: &[u8]) {
        let mut f = std::fs::File::from(fd);
        let _ = f.write_all(bytes);
    }

    impl Dispatch<ExtDataControlSourceV1, ()> for State {
        fn event(
            state: &mut Self,
            _: &ExtDataControlSourceV1,
            event: ext_data_control_source_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                ext_data_control_source_v1::Event::Send { mime_type, fd } => {
                    if let Some(bytes) = state
                        .serve_snap
                        .as_ref()
                        .and_then(|s| s.items.get(&mime_type))
                    {
                        write_fd_bytes(fd, bytes);
                    }
                }
                ext_data_control_source_v1::Event::Cancelled => {
                    if let Some(flag) = &state.cancelled {
                        flag.store(true, Ordering::Release);
                    }
                }
                _ => {}
            }
        }
    }

    impl Dispatch<ZwlrDataControlSourceV1, ()> for State {
        fn event(
            state: &mut Self,
            _: &ZwlrDataControlSourceV1,
            event: zwlr_data_control_source_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                zwlr_data_control_source_v1::Event::Send { mime_type, fd } => {
                    if let Some(bytes) = state
                        .serve_snap
                        .as_ref()
                        .and_then(|s| s.items.get(&mime_type))
                    {
                        write_fd_bytes(fd, bytes);
                    }
                }
                zwlr_data_control_source_v1::Event::Cancelled => {
                    if let Some(flag) = &state.cancelled {
                        flag.store(true, Ordering::Release);
                    }
                }
                _ => {}
            }
        }
    }

    fn read_offer(fd: OwnedFd, budget: usize) -> Result<Vec<u8>, String> {
        let mut file = std::fs::File::from(fd);
        let mut data = Vec::new();
        let mut chunk = [0u8; 8192];
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut poll = libc::pollfd {
            fd: file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        while Instant::now() < deadline {
            if unsafe { libc::poll(&mut poll, 1, 100) } <= 0 {
                continue;
            }
            let count = file.read(&mut chunk).map_err(|e| e.to_string())?;
            if count == 0 {
                return Ok(data);
            }
            if data.len() + count > budget {
                return Err("clipboard too large".into());
            }
            data.extend_from_slice(&chunk[..count]);
        }
        Err("clipboard read timeout".into())
    }

    fn make_pipe() -> Result<(OwnedFd, OwnedFd), String> {
        use std::os::fd::FromRawFd;
        let mut fds = [0_i32; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return Err("pipe2 failed".into());
        }
        unsafe { Ok((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))) }
    }

    pub fn is_supported() -> bool {
        let Ok(conn) = Connection::connect_to_env() else {
            return false;
        };
        let mut queue = conn.new_event_queue::<State>();
        let qh = queue.handle();
        let mut state = State::default();
        let _reg = conn.display().get_registry(&qh, ());
        let _ = queue.roundtrip(&mut state);
        state.seat.is_some() && (state.ext_mgr.is_some() || state.wlr_mgr.is_some())
    }

    pub fn read_snapshot() -> Result<ClipboardSnapshot, String> {
        let conn = Connection::connect_to_env().map_err(|e| format!("wl connect: {e}"))?;
        let mut queue = conn.new_event_queue::<State>();
        let qh = queue.handle();
        let mut state = State::default();
        let _reg = conn.display().get_registry(&qh, ());
        queue
            .roundtrip(&mut state)
            .map_err(|e| format!("wl roundtrip: {e}"))?;
        let seat = state.seat.clone().ok_or("no wl_seat")?;
        let mgr = if let Some(m) = state.ext_mgr.clone() {
            Manager::Ext(m)
        } else if let Some(m) = state.wlr_mgr.clone() {
            Manager::Wlr(m)
        } else {
            return Err("no data-control manager".into());
        };
        match mgr {
            Manager::Ext(m) => {
                let _dev = m.get_data_device(&seat, &qh, ());
                queue
                    .roundtrip(&mut state)
                    .map_err(|e| format!("wl offer: {e}"))?;
                let mut snap = ClipboardSnapshot::default();
                if let Some(offer) = state.ext_offer.clone() {
                    let mimes: Vec<String> = state
                        .offer_mimes
                        .iter()
                        .filter(|m| is_transferable_mime(m))
                        .cloned()
                        .collect();
                    for mime in mimes {
                        let Ok((rd, wr)) = make_pipe() else { continue };
                        offer.receive(mime.clone(), wr.as_fd());
                        drop(wr);
                        let _ = conn.flush();
                        let data = read_offer(rd, MAX_SNAPSHOT_BYTES - snap.total_bytes)?;
                        snap.total_bytes += data.len();
                        snap.items.insert(mime, data);
                    }
                }
                Ok(snap)
            }
            Manager::Wlr(m) => {
                let _dev = m.get_data_device(&seat, &qh, ());
                queue
                    .roundtrip(&mut state)
                    .map_err(|e| format!("wl offer: {e}"))?;
                let mut snap = ClipboardSnapshot::default();
                if let Some(offer) = state.wlr_offer.clone() {
                    let mimes: Vec<String> = state
                        .offer_mimes
                        .iter()
                        .filter(|m| is_transferable_mime(m))
                        .cloned()
                        .collect();
                    for mime in mimes {
                        let Ok((rd, wr)) = make_pipe() else { continue };
                        offer.receive(mime.clone(), wr.as_fd());
                        drop(wr);
                        let _ = conn.flush();
                        let data = read_offer(rd, MAX_SNAPSHOT_BYTES - snap.total_bytes)?;
                        snap.total_bytes += data.len();
                        snap.items.insert(mime, data);
                    }
                }
                Ok(snap)
            }
        }
    }

    pub fn serve_snapshot_background(
        snap: ClipboardSnapshot,
        stop: Arc<AtomicBool>,
        external_changed: Option<Arc<AtomicBool>>,
    ) -> Result<(), String> {
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        thread::Builder::new()
            .name("wl-clipboard-owner".into())
            .spawn(move || {
                let Ok(conn) = Connection::connect_to_env() else {
                    let _ = ready_tx.send(Err("wl connect failed".into()));
                    return;
                };
                let mut queue = conn.new_event_queue::<State>();
                let qh = queue.handle();
                let mut state = State {
                    serve_snap: Some(snap.clone()),
                    cancelled: external_changed.clone(),
                    ..Default::default()
                };
                let _reg = conn.display().get_registry(&qh, ());
                if queue.roundtrip(&mut state).is_err() {
                    let _ = ready_tx.send(Err("wl roundtrip failed".into()));
                    return;
                }
                let Some(seat) = state.seat.clone() else {
                    let _ = ready_tx.send(Err("no wl_seat".into()));
                    return;
                };
                if let Some(mgr) = state.ext_mgr.clone() {
                    let dev = mgr.get_data_device(&seat, &qh, ());
                    let src = mgr.create_data_source(&qh, ());
                    for mime in snap.items.keys() {
                        src.offer(mime.clone());
                    }
                    dev.set_selection(Some(&src));
                } else if let Some(mgr) = state.wlr_mgr.clone() {
                    let dev = mgr.get_data_device(&seat, &qh, ());
                    let src = mgr.create_data_source(&qh, ());
                    for mime in snap.items.keys() {
                        src.offer(mime.clone());
                    }
                    dev.set_selection(Some(&src));
                } else {
                    let _ = ready_tx.send(Err("no data-control".into()));
                    return;
                }
                if conn.flush().is_err() || ready_tx.send(Ok(())).is_err() {
                    return;
                }

                while !stop.load(Ordering::Acquire) {
                    if external_changed
                        .as_ref()
                        .is_some_and(|f| f.load(Ordering::Acquire))
                    {
                        break;
                    }
                    if let Some(guard) = conn.prepare_read() {
                        let fd = conn.as_fd().as_raw_fd();
                        let mut pfd = libc::pollfd {
                            fd,
                            events: libc::POLLIN,
                            revents: 0,
                        };
                        let polled = unsafe { libc::poll(&mut pfd, 1, 50) };
                        if polled > 0 {
                            let _ = guard.read();
                        } else {
                            drop(guard);
                        }
                    }
                    if queue.dispatch_pending(&mut state).is_err() {
                        break;
                    }
                    let _ = conn.flush();
                }
            })
            .map_err(|e| format!("spawn wl clipboard thread: {e}"))?;

        ready_rx
            .recv_timeout(Duration::from_secs(1))
            .map_err(|_| "Тайм-аут публикации Wayland clipboard".to_string())?
    }
}

mod x11_backend {
    use std::sync::mpsc;

    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{
        Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, PropMode, SelectionNotifyEvent,
        Window, WindowClass,
    };
    use x11rb::protocol::xtest::ConnectionExt as _;
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;

    use super::*;

    fn intern(conn: &RustConnection, name: &str) -> Result<Atom, String> {
        // Unit tests must never take ownership of the user's real selection.
        #[cfg(test)]
        let name = if name == "CLIPBOARD" {
            "DICTOR_TEST_SELECTION"
        } else {
            name
        };
        conn.intern_atom(false, name.as_bytes())
            .map_err(|e| format!("intern {name}: {e}"))?
            .reply()
            .map(|r| r.atom)
            .map_err(|e| format!("intern reply {name}: {e}"))
    }

    pub fn is_available() -> bool {
        RustConnection::connect(None).is_ok()
    }

    pub fn xtest_available() -> bool {
        let Ok((conn, _)) = RustConnection::connect(None) else {
            return false;
        };
        conn.xtest_get_version(2, 1)
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some()
    }

    pub fn active_window() -> Option<WindowTarget> {
        let (conn, screen_num) = RustConnection::connect(None).ok()?;
        let root = conn.setup().roots[screen_num].root;
        let atom = intern(&conn, "_NET_ACTIVE_WINDOW").ok()?;
        let prop = conn
            .get_property(false, root, atom, AtomEnum::WINDOW, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        let win = prop.value32()?.next()?;
        (win != 0).then_some(win as u64)
    }

    pub fn window_class(win: WindowTarget) -> Option<String> {
        let (conn, _) = RustConnection::connect(None).ok()?;
        let prop = conn
            .get_property(
                false,
                win as Window,
                AtomEnum::WM_CLASS,
                AtomEnum::STRING,
                0,
                64,
            )
            .ok()?
            .reply()
            .ok()?;
        Some(String::from_utf8_lossy(&prop.value).into_owned())
    }

    pub fn clipboard_owner() -> Option<Window> {
        let (conn, _) = RustConnection::connect(None).ok()?;
        let clip = intern(&conn, "CLIPBOARD").ok()?;
        let owner = conn.get_selection_owner(clip).ok()?.reply().ok()?.owner;
        (owner != x11rb::NONE).then_some(owner)
    }

    pub fn send_ctrl_v(owner: Window, target: WindowTarget) -> Result<(), String> {
        let (conn, screen_num) =
            RustConnection::connect(None).map_err(|e| format!("x11 connect: {e}"))?;
        let root = conn.setup().roots[screen_num].root;
        let clipboard = intern(&conn, "CLIPBOARD")?;
        let active = intern(&conn, "_NET_ACTIVE_WINDOW")?;
        // Serialize the short check + XTest sequence on this connection only.
        // Any early return drops the connection, releasing the server grab.
        conn.grab_server().map_err(|e| e.to_string())?;
        let focused = conn
            .get_property(false, root, active, AtomEnum::WINDOW, 0, 1)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        if focused.value32().and_then(|mut it| it.next()) != Some(target as Window)
            || conn
                .get_selection_owner(clipboard)
                .map_err(|e| e.to_string())?
                .reply()
                .map_err(|e| e.to_string())?
                .owner
                != owner
            || any_modifier_pressed()
        {
            return Err("clipboard, modifiers or focus changed".into());
        }
        // На X11 (evdev) KEY_LEFTCTRL=29 (+8=37), KEY_V=47 (+8=55).
        const XKC_LCTRL: u8 = 37;
        const XKC_V: u8 = 55;
        conn.xtest_fake_input(
            x11rb::protocol::xproto::KEY_PRESS_EVENT,
            XKC_LCTRL,
            0,
            root,
            0,
            0,
            0,
        )
        .map_err(|e| format!("xtest ctrl down: {e}"))?;
        conn.xtest_fake_input(
            x11rb::protocol::xproto::KEY_PRESS_EVENT,
            XKC_V,
            0,
            root,
            0,
            0,
            0,
        )
        .map_err(|e| format!("xtest v down: {e}"))?;
        conn.xtest_fake_input(
            x11rb::protocol::xproto::KEY_RELEASE_EVENT,
            XKC_V,
            0,
            root,
            0,
            0,
            0,
        )
        .map_err(|e| format!("xtest v up: {e}"))?;
        conn.xtest_fake_input(
            x11rb::protocol::xproto::KEY_RELEASE_EVENT,
            XKC_LCTRL,
            0,
            root,
            0,
            0,
            0,
        )
        .map_err(|e| format!("xtest ctrl up: {e}"))?;
        conn.ungrab_server().map_err(|e| e.to_string())?;
        conn.flush().map_err(|e| format!("xtest flush: {e}"))
    }

    fn read_target_bytes(
        conn: &RustConnection,
        win: Window,
        clipboard: Atom,
        target: Atom,
        prop: Atom,
    ) -> Result<Vec<u8>, String> {
        conn.delete_property(win, prop).map_err(|e| e.to_string())?;
        conn.convert_selection(win, clipboard, target, prop, x11rb::CURRENT_TIME)
            .map_err(|e| e.to_string())?;
        conn.flush().map_err(|e| e.to_string())?;

        let deadline = Instant::now() + X11_OWNER_POLL_TIMEOUT;
        while Instant::now() < deadline {
            if let Ok(Some(Event::SelectionNotify(ev))) = conn.poll_for_event()
                && ev.requestor == win
                && ev.selection == clipboard
                && ev.target == target
            {
                if ev.property == x11rb::NONE {
                    return Err("selection conversion rejected".into());
                }
                let reply = conn
                    .get_property(
                        true,
                        win,
                        prop,
                        AtomEnum::ANY,
                        0,
                        (MAX_SNAPSHOT_BYTES / 4) as u32,
                    )
                    .map_err(|e| e.to_string())?
                    .reply()
                    .map_err(|e| e.to_string())?;
                if reply.type_ == intern(conn, "INCR")? {
                    // Deleting the INCR header above signals readiness for the first chunk.
                    let mut bytes = Vec::new();
                    let end = Instant::now() + SELECTION_READ_TIMEOUT;
                    while Instant::now() < end {
                        match conn.poll_for_event().map_err(|e| e.to_string())? {
                            Some(Event::PropertyNotify(change))
                                if change.window == win
                                    && change.atom == prop
                                    && change.state
                                        == x11rb::protocol::xproto::Property::NEW_VALUE =>
                            {
                                let chunk = conn
                                    .get_property(
                                        true,
                                        win,
                                        prop,
                                        AtomEnum::ANY,
                                        0,
                                        (MAX_SNAPSHOT_BYTES / 4) as u32,
                                    )
                                    .map_err(|e| e.to_string())?
                                    .reply()
                                    .map_err(|e| e.to_string())?;
                                if chunk.bytes_after != 0
                                    || chunk.format != 8
                                    || bytes.len() + chunk.value.len() > MAX_SNAPSHOT_BYTES
                                {
                                    return Err("invalid INCR data".into());
                                }
                                if chunk.value.is_empty() {
                                    return Ok(bytes);
                                }
                                bytes.extend_from_slice(&chunk.value);
                            }
                            None => thread::sleep(Duration::from_millis(2)),
                            _ => {}
                        }
                    }
                    return Err("INCR timeout".into());
                }
                if reply.bytes_after != 0
                    || reply.type_ == x11rb::NONE
                    || (if target == intern(conn, "TARGETS")? {
                        reply.format != 32 || reply.type_ != u32::from(AtomEnum::ATOM)
                    } else {
                        reply.format != 8
                    })
                {
                    return Err("incomplete or unsupported selection".into());
                }
                return Ok(reply.value);
            }
            thread::sleep(Duration::from_millis(5));
        }
        Err("selection conversion timeout".into())
    }

    pub fn read_snapshot() -> Result<ClipboardSnapshot, String> {
        let (conn, screen_num) = RustConnection::connect(None).map_err(|e| e.to_string())?;
        let screen = &conn.setup().roots[screen_num];
        let win = conn.generate_id().map_err(|e| e.to_string())?;
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            win,
            screen.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            screen.root_visual,
            &CreateWindowAux::new().event_mask(x11rb::protocol::xproto::EventMask::PROPERTY_CHANGE),
        )
        .map_err(|e| e.to_string())?;
        let clipboard = intern(&conn, "CLIPBOARD")?;
        let targets_atom = intern(&conn, "TARGETS")?;
        let prop = intern(&conn, "DICTOR_CLIP_TMP")?;

        let owner = conn
            .get_selection_owner(clipboard)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?
            .owner;
        if owner == x11rb::NONE {
            let _ = conn.destroy_window(win);
            return Ok(ClipboardSnapshot::default());
        }

        let targets_raw = read_target_bytes(&conn, win, clipboard, targets_atom, prop)?;
        if !targets_raw.len().is_multiple_of(4) || targets_raw.len() > 4096 {
            return Err("invalid TARGETS".into());
        }
        let mut snap = ClipboardSnapshot::default();
        let deadline = Instant::now() + Duration::from_secs(2);
        for chunk in targets_raw.as_chunks::<4>().0 {
            let atom = u32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let Some(name_reply) = conn.get_atom_name(atom).ok().and_then(|c| c.reply().ok())
            else {
                return Err("invalid selection atom".into());
            };
            let name = String::from_utf8_lossy(&name_reply.name).into_owned();
            if !is_transferable_mime(&name) || snap.items.contains_key(&name) {
                continue;
            }
            if Instant::now() >= deadline {
                return Err("snapshot timeout".into());
            }
            let bytes = read_target_bytes(&conn, win, clipboard, atom, prop)?;
            if snap.total_bytes + bytes.len() > MAX_SNAPSHOT_BYTES {
                return Err("clipboard too large".into());
            }
            snap.total_bytes += bytes.len();
            snap.items.insert(name, bytes);
        }
        if snap.is_empty() {
            return Err("no transferable targets".into());
        }
        let _ = conn.destroy_window(win);
        let _ = conn.flush();
        Ok(snap)
    }

    pub fn serve_snapshot_background(
        snap: ClipboardSnapshot,
        stop: Arc<AtomicBool>,
        expected_owner: Option<Window>,
        read: Option<mpsc::SyncSender<()>>,
    ) -> Result<Window, String> {
        let (ready_tx, ready_rx) = mpsc::channel::<Result<Window, String>>();
        thread::Builder::new()
            .name("x11-clipboard-owner".into())
            .spawn(move || {
                let Ok((conn, screen_num)) = RustConnection::connect(None) else {
                    let _ = ready_tx.send(Err("x11 connect failed".into()));
                    return;
                };
                let screen = &conn.setup().roots[screen_num];
                let Ok(win) = conn.generate_id() else {
                    let _ = ready_tx.send(Err("x11 id failed".into()));
                    return;
                };
                if conn
                    .create_window(
                        x11rb::COPY_DEPTH_FROM_PARENT,
                        win,
                        screen.root,
                        0,
                        0,
                        1,
                        1,
                        0,
                        WindowClass::INPUT_ONLY,
                        screen.root_visual,
                        &CreateWindowAux::new(),
                    )
                    .is_err()
                {
                    let _ = ready_tx.send(Err("x11 window failed".into()));
                    return;
                }
                let Ok(clipboard) = intern(&conn, "CLIPBOARD") else {
                    let _ = ready_tx.send(Err("intern CLIPBOARD failed".into()));
                    return;
                };
                let Ok(targets_atom) = intern(&conn, "TARGETS") else {
                    let _ = ready_tx.send(Err("intern TARGETS failed".into()));
                    return;
                };

                let mut atom_map: Vec<(Atom, Vec<u8>)> = Vec::new();
                for (mime, bytes) in &snap.items {
                    if let Ok(a) = intern(&conn, mime) {
                        atom_map.push((a, bytes.clone()));
                    }
                }
                let target_atoms: Vec<Atom> = atom_map.iter().map(|(a, _)| *a).collect();

                let current_owner = || {
                    conn.get_selection_owner(clipboard)
                        .ok()?
                        .reply()
                        .ok()
                        .map(|r| r.owner)
                };
                if conn.grab_server().is_err()
                    || (expected_owner.is_some() && current_owner() != expected_owner)
                    || conn
                        .set_selection_owner(win, clipboard, x11rb::CURRENT_TIME)
                        .is_err()
                    || current_owner() != Some(win)
                    || conn.ungrab_server().is_err()
                    || conn.flush().is_err()
                {
                    let _ = ready_tx.send(Err("selection owner changed".into()));
                    return;
                }
                if ready_tx.send(Ok(win)).is_err() {
                    return;
                }

                let fd = conn.stream().as_raw_fd();
                while !stop.load(Ordering::Acquire) {
                    let mut pfd = libc::pollfd {
                        fd,
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    unsafe {
                        let _ = libc::poll(&mut pfd, 1, 50);
                    }
                    loop {
                        match conn.poll_for_event() {
                            Ok(Some(Event::SelectionClear(ev))) if ev.selection == clipboard => {
                                let _ = conn.destroy_window(win);
                                return;
                            }
                            Ok(Some(Event::SelectionRequest(req))) => {
                                let prop = if req.property == x11rb::NONE {
                                    req.target
                                } else {
                                    req.property
                                };
                                let served = if req.target == targets_atom {
                                    conn.change_property32(
                                        PropMode::REPLACE,
                                        req.requestor,
                                        prop,
                                        AtomEnum::ATOM,
                                        &target_atoms,
                                    )
                                    .is_ok_and(|cookie| cookie.check().is_ok())
                                } else if let Some((_, data)) =
                                    atom_map.iter().find(|(a, _)| *a == req.target)
                                {
                                    // Stay below the core X11 request limit even without BIG-REQUESTS.
                                    let mut offset = 0;
                                    loop {
                                        let end = (offset + 60 * 1024).min(data.len());
                                        let mode = if offset == 0 {
                                            PropMode::REPLACE
                                        } else {
                                            PropMode::APPEND
                                        };
                                        if !conn
                                            .change_property8(
                                                mode,
                                                req.requestor,
                                                prop,
                                                req.target,
                                                &data[offset..end],
                                            )
                                            .is_ok_and(|cookie| cookie.check().is_ok())
                                        {
                                            break false;
                                        }
                                        if end == data.len() {
                                            break true;
                                        }
                                        offset = end;
                                    }
                                } else {
                                    false
                                };
                                let notify = SelectionNotifyEvent {
                                    response_type: x11rb::protocol::xproto::SELECTION_NOTIFY_EVENT,
                                    sequence: 0,
                                    time: req.time,
                                    requestor: req.requestor,
                                    selection: req.selection,
                                    target: req.target,
                                    property: if served { prop } else { x11rb::NONE },
                                };
                                let notified = conn
                                    .send_event(
                                        false,
                                        req.requestor,
                                        x11rb::protocol::xproto::EventMask::NO_EVENT,
                                        notify,
                                    )
                                    .is_ok_and(|cookie| cookie.check().is_ok());
                                if notified
                                    && served
                                    && req.target != targets_atom
                                    && let Some(read) = &read
                                {
                                    let _ = read.try_send(());
                                }
                            }
                            Ok(Some(_)) => {}
                            Ok(None) => break,
                            Err(_) => {
                                let _ = conn.destroy_window(win);
                                return;
                            }
                        }
                    }
                }
                let _ = conn.destroy_window(win);
                let _ = conn.flush();
            })
            .map_err(|e| format!("spawn x11 clipboard thread: {e}"))?;

        ready_rx
            .recv_timeout(Duration::from_secs(1))
            .map_err(|_| "Тайм-аут публикации X11 clipboard".to_string())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an X server; uses a private selection, never CLIPBOARD"]
    fn x11_private_selection_roundtrip() {
        let snap = ClipboardSnapshot {
            items: BTreeMap::from([
                ("UTF8_STRING".into(), "Пример".as_bytes().to_vec()),
                ("text/html".into(), b"<p>Hello</p>".to_vec()),
                ("text/rtf".into(), b"{rtf}".to_vec()),
                ("text/uri-list".into(), b"file:///example".to_vec()),
                ("image/png".into(), vec![42; 512 * 1024]),
            ]),
            ..Default::default()
        };
        let publish = |snapshot, owner| {
            x11_backend::serve_snapshot_background(
                snapshot,
                Arc::new(AtomicBool::new(false)),
                Some(owner),
                None,
            )
        };
        let old = publish(snap.clone(), 0).unwrap();
        let saved = x11_backend::read_snapshot().unwrap();
        assert_eq!(saved.items, snap.items);
        let mut phrase = ClipboardSnapshot::default();
        phrase
            .items
            .insert("UTF8_STRING".into(), b"dictor".to_vec());
        let temp = publish(phrase.clone(), old).unwrap();
        let restored = publish(saved.clone(), temp).unwrap();
        assert_eq!(x11_backend::read_snapshot().unwrap().items, snap.items);
        let external = publish(phrase.clone(), restored).unwrap();
        assert!(publish(saved, restored).is_err());
        assert_eq!(x11_backend::clipboard_owner(), Some(external));
        assert_eq!(x11_backend::read_snapshot().unwrap().items, phrase.items);
    }

    #[test]
    fn delivery_planner_respects_all_guards() {
        let full_x11 = ClipboardCaps {
            is_wayland: false,
            can_read_clipboard: true,
            can_write_clipboard: true,
            can_inject_ctrl_v: true,
            can_track_target: true,
            target_is_terminal: false,
        };
        assert_eq!(plan_delivery(full_x11, true, true), DeliveryPlan::SkipEmpty);
        assert_eq!(
            plan_delivery(full_x11, true, false),
            DeliveryPlan::AutoPasteAndRestore
        );
        assert!(matches!(
            plan_delivery(full_x11, false, false),
            DeliveryPlan::CopyManualOnly(_)
        ));
        let term = ClipboardCaps {
            target_is_terminal: true,
            ..full_x11
        };
        assert!(matches!(
            plan_delivery(term, true, false),
            DeliveryPlan::CopyManualOnly(_)
        ));
        let no_write = ClipboardCaps {
            can_write_clipboard: false,
            ..full_x11
        };
        assert!(matches!(
            plan_delivery(no_write, true, false),
            DeliveryPlan::ManualCopyNeeded(_)
        ));
        let wl_no_read = ClipboardCaps {
            is_wayland: true,
            can_read_clipboard: false,
            can_track_target: false,
            ..full_x11
        };
        assert!(matches!(
            plan_delivery(wl_no_read, true, false),
            DeliveryPlan::CopyManualOnly(_)
        ));
    }

    #[test]
    fn delivery_owner_refuses_overwrite_and_restore_after_external_copy() {
        let mut snap = ClipboardSnapshot::default();
        snap.items.insert("text/plain".into(), b"old".to_vec());
        snap.total_bytes = 3;

        let mut owner = DeliveryOwnerState::new(Some(10), Some(snap));
        assert!(owner.should_publish(Some(10)));
        assert!(!owner.should_publish(Some(99)));
        owner.mark_published();
        assert!(owner.should_restore(true));
        assert!(!owner.should_restore(false));
        owner.on_external_owner_change();
        assert!(!owner.should_restore(true));
    }

    #[test]
    fn identifies_known_terminals() {
        assert!(is_terminal_class("gnome-terminal-server\0Gnome-terminal"));
        assert!(is_terminal_class("kitty\0kitty"));
        assert!(!is_terminal_class("code\0Code"));
        assert!(!is_terminal_class("obsidian\0obsidian"));
    }
}
