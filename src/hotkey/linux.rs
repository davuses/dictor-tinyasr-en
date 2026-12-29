use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;

use crate::hotkey::binding::{
    HotkeyBinding, TriggerMode, VK_ESCAPE, VK_LWIN, VK_RWIN, evdev_code_to_vk,
};
use crate::hotkey::state::{DictationPhase, HotkeyCommand, HotkeyStateMachine, KeyInputEvent};
use crate::storage::logger::{LogLevel, log_event};

/// Имя виртуальной клавиатуры Диктора для исключения собственных событий в `evdev`.
pub const VIRTUAL_KEYBOARD_NAME: &str = "Dictor Virtual Keyboard";

/// Фактически активный механизм глобальных горячих клавиш на Linux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyBackendKind {
    XInput2,
    Evdev,
    Portal,
    CliOnly,
}

impl HotkeyBackendKind {
    pub fn label_ru(self) -> &'static str {
        match self {
            Self::XInput2 => "X11 (XInput2)",
            Self::Evdev => "Wayland (evdev)",
            Self::Portal => "Wayland (портал GlobalShortcuts)",
            Self::CliOnly => "Только команды CLI / системные клавиши",
        }
    }
}

/// Описание фактических возможностей и ограничений перехвата на текущей сессии.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyCapabilities {
    pub backend: HotkeyBackendKind,
    pub session_is_wayland: bool,
    pub has_x11_display: bool,
    pub has_evdev_access: bool,
    pub has_uinput_access: bool,
    pub has_portal_global_shortcuts: bool,
    pub supports_hold: bool,
    pub supports_esc_cancel: bool,
    pub supports_modifier_only: bool,
    pub supports_suppress_super: bool,
    pub status_summary: String,
}

/// Чистый выбор бэкенда без опоры на `DISPLAY` как признак X11-сессии.
pub fn select_hotkey_backend(
    is_wayland: bool,
    has_x11: bool,
    has_evdev: bool,
    has_portal: bool,
) -> HotkeyBackendKind {
    if !is_wayland && has_x11 {
        HotkeyBackendKind::XInput2
    } else if is_wayland && has_evdev {
        HotkeyBackendKind::Evdev
    } else if has_portal {
        HotkeyBackendKind::Portal
    } else {
        HotkeyBackendKind::CliOnly
    }
}

/// Определяет, запущено ли приложение в Wayland-сессии.
pub fn is_session_wayland() -> bool {
    if let Ok(kind) = std::env::var("XDG_SESSION_TYPE") {
        let lower = kind.trim().to_ascii_lowercase();
        if lower == "wayland" {
            return true;
        }
        if lower == "x11" {
            return false;
        }
    }
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

pub fn has_x11_display() -> bool {
    std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
}

pub fn has_writable_uinput() -> bool {
    OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open("/dev/uinput")
        .is_ok()
}

/// Проверяет, есть ли хотя бы одно доступное для чтения устройство клавиатуры `/dev/input/event*`.
pub fn has_readable_keyboard_evdev() -> bool {
    !discover_keyboard_devices().is_empty()
}

/// Проверяет наличие интерфейса `org.freedesktop.portal.GlobalShortcuts` на сессионной шине.
pub fn probe_portal_global_shortcuts() -> bool {
    futures_lite::future::block_on(futures_lite::future::race(
        async {
            let Ok(conn) = zbus::Connection::session().await else {
                return false;
            };
            conn.call_method(
                Some(PORTAL),
                DESKTOP,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(SHORTCUTS, "version"),
            )
            .await
            .is_ok()
        },
        async {
            async_io::Timer::after(Duration::from_millis(900)).await;
            false
        },
    ))
}

/// Собирает фактические возможности текущей сессии (для UI и тестов).
pub fn build_capabilities(
    is_wayland: bool,
    has_x11: bool,
    has_evdev: bool,
    has_uinput: bool,
    has_portal: bool,
) -> HotkeyCapabilities {
    let backend = select_hotkey_backend(is_wayland, has_x11, has_evdev, has_portal);
    let (supports_hold, supports_esc_cancel, supports_modifier_only, supports_suppress_super, status_summary) =
        match backend {
            HotkeyBackendKind::XInput2 => (
                true,
                true,
                true,
                false,
                "X11: полный перехват (удержание, гибрид, Esc). Обзор Super зависит от настроек DE.".into(),
            ),
            HotkeyBackendKind::Evdev => (
                true,
                true,
                true,
                false,
                "Wayland (evdev): удержание и Esc доступны. Целевое окно нельзя проверить — вставляйте текст вручную. Системный обзор Super не подавляется.".into(),
            ),
            HotkeyBackendKind::Portal => (
                false,
                false,
                false,
                false,
                "Wayland (GlobalShortcuts): доступно только переключение без удержания, Esc и сочетаний из одних модификаторов.".into(),
            ),
            HotkeyBackendKind::CliOnly => (
                false,
                false,
                false,
                false,
                "Нет прав на глобальный перехват: настройте системные клавиши на `dictor --toggle` / `--cancel` или включите доступ uaccess в Настройках.".into(),
            ),
        };

    HotkeyCapabilities {
        backend,
        session_is_wayland: is_wayland,
        has_x11_display: has_x11,
        has_evdev_access: has_evdev,
        has_uinput_access: has_uinput,
        has_portal_global_shortcuts: has_portal,
        supports_hold,
        supports_esc_cancel,
        supports_modifier_only,
        supports_suppress_super,
        status_summary,
    }
}

pub fn probe_capabilities() -> HotkeyCapabilities {
    let is_wayland = is_session_wayland();
    let has_x11 = has_x11_display();
    let has_evdev = is_wayland && has_readable_keyboard_evdev();
    let has_uinput = is_wayland && EVDEV_ALLOWED.load(Ordering::Acquire) && has_writable_uinput();
    let has_portal = if is_wayland && !has_evdev {
        probe_portal_global_shortcuts()
    } else {
        false
    };
    build_capabilities(is_wayland, has_x11, has_evdev, has_uinput, has_portal)
}

/// Manual recovery without relying on a transient AppImage mount point.
pub fn manual_input_setup_instructions() -> &'static str {
    match crate::update::current_linux_install_kind() {
        crate::update::InstallKind::Deb => {
            "Включить доступ: sudo /usr/share/dictor/setup-input.sh install\nОтозвать: sudo /usr/share/dictor/setup-input.sh remove\nБез прав: dictor --toggle / dictor --cancel"
        }
        crate::update::InstallKind::Portable => {
            "Из папки распакованного архива:\nsudo ./setup-input.sh install\nОтзыв: sudo ./setup-input.sh remove\nБез прав: ./dictor --toggle / ./dictor --cancel"
        }
        crate::update::InstallKind::AppImage => {
            "В пустой папке извлеките AppImage (укажите имя файла):\n./Dictor-linux-x86_64.AppImage --appimage-extract\nsudo ./squashfs-root/usr/share/dictor/setup-input.sh install\nОтзыв: sudo ./squashfs-root/usr/share/dictor/setup-input.sh remove\nБез прав: ./Dictor-linux-x86_64.AppImage --toggle / --cancel"
        }
    }
}

// Fixed build-time inputs only. No script, rule or shell fragment from a writable
// download directory is passed to the administrator, even for a portable install.
const SETUP_INPUT: &str = concat!(
    "read_rule() { cat <<'DICTOR_RULE'\n",
    include_str!("../../packaging/linux/70-dictor.rules"),
    "\nDICTOR_RULE\n}\n",
    include_str!("../../packaging/linux/setup-input.sh"),
);

pub fn run_uaccess_helper(install: bool) -> Result<String, String> {
    let action = if install { "install" } else { "remove" };
    let output = std::process::Command::new("/usr/bin/pkexec")
        .args([
            "/bin/bash",
            "-c",
            &SETUP_INPUT.replace("\r\n", "\n"),
            "dictor-input",
            action,
        ])
        .output()
        .map_err(|e| format!("Не удалось запустить pkexec: {e}"))?;
    if output.status.success() {
        let _ = LinuxKeyboardHook::refresh_capabilities();
        Ok(if install {
            "Доступ uaccess включён для активной локальной сессии.".into()
        } else {
            "Правила доступа Диктора удалены.".into()
        })
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        if msg.is_empty() {
            Err("Настройка отменена пользователем или завершилась ошибкой.".into())
        } else {
            Err(format!("Настройка не выполнена: {msg}"))
        }
    }
}

/// На linux x86_64 `struct input_event` = 24 байта.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct LinuxInputEvent {
    tv_sec: i64,
    tv_usec: i64,
    type_: u16,
    code: u16,
    value: i32,
}

const EV_KEY: u16 = 0x01;
const KEY_CNT: usize = 768;
const KEY_SPACE: u16 = 57;
const KEY_ENTER: u16 = 28;
const KEY_A: u16 = 30;
const KEY_Z: u16 = 44;
const KEY_LEFTCTRL: u16 = 29;

const IOC_NRBITS: u32 = 8;
const IOC_TYPEBITS: u32 = 8;
const IOC_SIZEBITS: u32 = 14;
const IOC_NRSHIFT: u32 = 0;
const IOC_TYPESHIFT: u32 = IOC_NRSHIFT + IOC_NRBITS;
const IOC_SIZESHIFT: u32 = IOC_TYPESHIFT + IOC_TYPEBITS;
const IOC_DIRSHIFT: u32 = IOC_SIZESHIFT + IOC_SIZEBITS;
const IOC_READ: u32 = 2;

const fn eviocgbit(ev: u8, len: usize) -> libc::c_ulong {
    // _IOC(_IOC_READ, 'E', 0x20 + ev, len)
    (((IOC_READ) << IOC_DIRSHIFT)
        | ((b'E' as u32) << IOC_TYPESHIFT)
        | ((0x20_u32 + ev as u32) << IOC_NRSHIFT)
        | ((len as u32) << IOC_SIZESHIFT)) as libc::c_ulong
}

const fn eviocgname(len: usize) -> libc::c_ulong {
    (((IOC_READ) << IOC_DIRSHIFT)
        | ((b'E' as u32) << IOC_TYPESHIFT)
        | (0x06_u32 << IOC_NRSHIFT)
        | ((len as u32) << IOC_SIZESHIFT)) as libc::c_ulong
}

fn bit_is_set(bits: &[u8], code: u16) -> bool {
    let idx = code as usize / 8;
    let bit = code as usize % 8;
    bits.get(idx).is_some_and(|b| (b & (1 << bit)) != 0)
}

fn is_keyboard_device(file: &File) -> bool {
    let mut name_buf = [0_u8; 128];
    let name_rc = unsafe {
        libc::ioctl(
            file.as_raw_fd(),
            eviocgname(name_buf.len()),
            name_buf.as_mut_ptr(),
        )
    };
    if name_rc > 0 {
        let end = name_buf[..name_rc as usize]
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(name_rc as usize);
        if let Ok(name) = std::str::from_utf8(&name_buf[..end])
            && name.contains(VIRTUAL_KEYBOARD_NAME)
        {
            return false;
        }
    }

    let mut key_bits = [0_u8; KEY_CNT.div_ceil(8)];
    let rc = unsafe {
        libc::ioctl(
            file.as_raw_fd(),
            eviocgbit(EV_KEY as u8, key_bits.len()),
            key_bits.as_mut_ptr(),
        )
    };
    if rc < 0 {
        return false;
    }
    bit_is_set(&key_bits, KEY_A)
        && bit_is_set(&key_bits, KEY_Z)
        && bit_is_set(&key_bits, KEY_SPACE)
        && bit_is_set(&key_bits, KEY_ENTER)
        && bit_is_set(&key_bits, KEY_LEFTCTRL)
}

fn discover_keyboard_devices() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if !EVDEV_ALLOWED.load(Ordering::Acquire) {
        return paths;
    }
    let Ok(entries) = fs::read_dir("/dev/input") else {
        return paths;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_s = name.to_string_lossy();
        if !name_s.starts_with("event") {
            continue;
        }
        let path = entry.path();
        if let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(&path)
            && is_keyboard_device(&file)
        {
            paths.push(path);
        }
    }
    paths.sort();
    paths
}

struct HookShared {
    sm: HotkeyStateMachine,
    tx: Sender<HotkeyCommand>,
    t0: Instant,
    capture_tx: Option<Sender<(u32, bool)>>,
    manual_recording: bool,
}

static HOOK_STATE: Mutex<Option<HookShared>> = Mutex::new(None);
static INJECTED_GUARD: AtomicBool = AtomicBool::new(false);
pub fn session_locked() -> bool {
    SESSION_LOCKED.load(Ordering::Acquire)
}

static EVDEV_ALLOWED: AtomicBool = AtomicBool::new(false);
static PORTAL_TOGGLE: AtomicBool = AtomicBool::new(false);

pub fn take_portal_toggle() -> bool {
    PORTAL_TOGGLE.swap(false, Ordering::AcqRel)
}

static SESSION_LOCKED: AtomicBool = AtomicBool::new(false);
static CACHED_CAPS: Mutex<Option<HotkeyCapabilities>> = Mutex::new(None);
static RELOAD_BACKEND: AtomicBool = AtomicBool::new(false);
static CURRENT_PRESSED_MODS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Помечает, что приложение само отправляет синтетический `Ctrl+V`.
pub fn set_injected_guard(active: bool) {
    INJECTED_GUARD.store(active, Ordering::Release);
}

/// Возвращает true, если сейчас удерживается какой-либо из основных модификаторов (по `evdev`/`XInput2`).
pub fn any_modifier_pressed() -> bool {
    CURRENT_PRESSED_MODS
        .lock()
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}

fn update_tracked_modifier(vk: u32, is_down: bool) {
    let is_mod = matches!(
        vk,
        crate::hotkey::binding::VK_LCONTROL
            | crate::hotkey::binding::VK_RCONTROL
            | crate::hotkey::binding::VK_LMENU
            | crate::hotkey::binding::VK_RMENU
            | crate::hotkey::binding::VK_LSHIFT
            | crate::hotkey::binding::VK_RSHIFT
            | VK_LWIN
            | VK_RWIN
    );
    if !is_mod {
        return;
    }
    if let Ok(mut mods) = CURRENT_PRESSED_MODS.lock() {
        if is_down {
            if !mods.contains(&vk) {
                mods.push(vk);
            }
        } else {
            mods.retain(|&m| m != vk);
        }
    }
}

fn process_vk_event(vk: u32, is_down: bool, is_injected: bool) {
    if !is_injected {
        update_tracked_modifier(vk, is_down);
    }
    let (cmd, tx) = {
        let Ok(mut guard) = HOOK_STATE.lock() else {
            return;
        };
        let Some(shared) = guard.as_mut() else {
            return;
        };
        if let Some(ctx) = shared.capture_tx.clone() {
            if !is_injected {
                if is_down && vk == VK_ESCAPE {
                    let _ = ctx.send((vk, true));
                    return;
                }
                let _ = ctx.send((vk, is_down));
            }
            return;
        }
        if shared.manual_recording && !is_injected && is_down && vk == VK_ESCAPE {
            let _ = shared.tx.send(HotkeyCommand::CancelRecording);
            return;
        }
        let now_ms = shared.t0.elapsed().as_millis() as u64;
        let outcome = shared.sm.on_key(KeyInputEvent {
            vk,
            is_down,
            is_injected,
            now_ms,
        });
        let command =
            if shared.manual_recording && outcome.command == Some(HotkeyCommand::StartRecording) {
                Some(HotkeyCommand::StopAndFinalize)
            } else {
                outcome.command
            };
        (command, shared.tx.clone())
    };
    if let Some(cmd) = cmd {
        let _ = tx.send(cmd);
    }
}

fn emit_direct_command(cmd: HotkeyCommand) {
    let tx = HOOK_STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|s| s.tx.clone()));
    if let Some(tx) = tx {
        let _ = tx.send(cmd);
    }
}

pub struct LinuxKeyboardHook {
    stop_flag: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    tick_thread: Option<JoinHandle<()>>,
    login_thread: Option<JoinHandle<()>>,
}

impl LinuxKeyboardHook {
    pub fn install(
        binding: HotkeyBinding,
        mode: TriggerMode,
        hold_threshold_ms: u32,
        cmd_tx: Sender<HotkeyCommand>,
    ) -> Result<Self, String> {
        {
            let mut guard = HOOK_STATE.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(HookShared {
                sm: HotkeyStateMachine::new(binding, mode, hold_threshold_ms),
                tx: cmd_tx,
                t0: Instant::now(),
                capture_tx: None,
                manual_recording: false,
            });
        }
        let initial = query_session_active();
        EVDEV_ALLOWED.store(initial == Some(true), Ordering::Release);
        SESSION_LOCKED.store(initial == Some(false), Ordering::Release);
        let caps = Self::refresh_capabilities();
        log_event(
            LogLevel::Info,
            "hotkey",
            format_args!("Linux hotkey backend selected: {:?}", caps.backend),
        );

        let stop_flag = Arc::new(AtomicBool::new(false));
        let worker_stop = stop_flag.clone();
        let worker = thread::Builder::new()
            .name("linux-hotkey-hook".into())
            .spawn(move || run_backend_supervisor(worker_stop))
            .map_err(|e| format!("Не удалось запустить поток перехвата клавиш: {e}"))?;

        let tick_stop = stop_flag.clone();
        let tick_thread = thread::Builder::new()
            .name("hotkey-tick".into())
            .spawn(move || run_tick_loop(tick_stop))
            .map_err(|e| format!("Не удалось запустить таймер хоткея: {e}"))?;

        let login_stop = stop_flag.clone();
        let login_thread = thread::Builder::new()
            .name("linux-login-monitor".into())
            .spawn(move || run_session_lock_monitor(login_stop))
            .ok();

        Ok(Self {
            stop_flag,
            worker: Some(worker),
            tick_thread: Some(tick_thread),
            login_thread,
        })
    }

    pub fn capabilities() -> HotkeyCapabilities {
        if let Ok(guard) = CACHED_CAPS.lock()
            && let Some(caps) = guard.as_ref()
        {
            return caps.clone();
        }
        Self::refresh_capabilities()
    }

    pub fn refresh_capabilities() -> HotkeyCapabilities {
        let caps = probe_capabilities();
        if let Ok(mut guard) = CACHED_CAPS.lock() {
            *guard = Some(caps.clone());
        }
        RELOAD_BACKEND.store(true, Ordering::Release);
        caps
    }

    pub fn update_config(binding: HotkeyBinding, mode: TriggerMode, hold_threshold_ms: u32) {
        if let Ok(mut guard) = HOOK_STATE.lock()
            && let Some(shared) = guard.as_mut()
        {
            shared.sm.set_config(binding, mode, hold_threshold_ms);
        }
    }

    pub fn set_paused(paused: bool) {
        if let Ok(mut guard) = HOOK_STATE.lock()
            && let Some(shared) = guard.as_mut()
        {
            shared.sm.set_paused(paused);
            if paused {
                shared.manual_recording = false;
                shared.sm.abort_recording();
            }
        }
    }

    pub fn set_capture_channel(tx: Option<Sender<(u32, bool)>>) {
        if let Ok(mut guard) = HOOK_STATE.lock()
            && let Some(shared) = guard.as_mut()
        {
            shared.sm.set_capturing(tx.is_some());
            shared.capture_tx = tx;
        }
    }

    pub fn mark_manual_recording() {
        if let Ok(mut guard) = HOOK_STATE.lock()
            && let Some(shared) = guard.as_mut()
        {
            shared.manual_recording = true;
        }
    }

    pub fn abort_recording() {
        if let Ok(mut guard) = HOOK_STATE.lock()
            && let Some(shared) = guard.as_mut()
        {
            shared.manual_recording = false;
            shared.sm.abort_recording();
        }
    }

    pub fn hold_finalization() {
        if let Ok(mut guard) = HOOK_STATE.lock()
            && let Some(shared) = guard.as_mut()
        {
            shared.manual_recording = false;
            shared.sm.hold_finalization();
        }
    }

    pub fn mark_finalization_done() {
        if let Ok(mut guard) = HOOK_STATE.lock()
            && let Some(shared) = guard.as_mut()
        {
            shared.manual_recording = false;
            shared.sm.mark_finalization_done();
        }
    }

    pub fn is_hands_free() -> bool {
        HOOK_STATE
            .lock()
            .ok()
            .and_then(|g| {
                g.as_ref().map(|s| {
                    s.manual_recording
                        || matches!(s.sm.phase(), DictationPhase::RecordingHandsFree { .. })
                })
            })
            .unwrap_or(false)
    }
}

impl Drop for LinuxKeyboardHook {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(j) = self.worker.take() {
            let _ = j.join();
        }
        if let Some(j) = self.tick_thread.take() {
            let _ = j.join();
        }
        if let Some(j) = self.login_thread.take() {
            let _ = j.join();
        }
        if let Ok(mut guard) = HOOK_STATE.lock() {
            *guard = None;
        }
        if let Ok(mut mods) = CURRENT_PRESSED_MODS.lock() {
            mods.clear();
        }
    }
}

fn run_tick_loop(stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(25));
        if let Ok(mut guard) = HOOK_STATE.lock()
            && let Some(shared) = guard.as_mut()
        {
            let now_ms = shared.t0.elapsed().as_millis() as u64;
            shared.sm.on_tick(now_ms);
        }
    }
}

/// Отслеживает блокировку сессии / сон через `systemd-logind` и закрывает `evdev`-дескрипторы (NFR-02).
fn run_session_lock_monitor(stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Acquire) {
        let active = query_session_active();
        // Never open raw input on an unverified session. If logind disappears,
        // retain any known lock instead of assuming an unlock.
        let allowed = active == Some(true);
        let locked = active.map_or_else(session_locked, |a| !a);
        let prev = SESSION_LOCKED.swap(locked, Ordering::AcqRel);
        let was_allowed = EVDEV_ALLOWED.swap(allowed, Ordering::AcqRel);
        if prev != locked || was_allowed != allowed {
            RELOAD_BACKEND.store(true, Ordering::Release);
            if locked || !allowed {
                PORTAL_TOGGLE.store(false, Ordering::Release);
                LinuxKeyboardHook::abort_recording();
                emit_direct_command(HotkeyCommand::CancelRecording);
                if let Ok(mut mods) = CURRENT_PRESSED_MODS.lock() {
                    mods.clear();
                }
            }
            LinuxKeyboardHook::refresh_capabilities();
        }
        for _ in 0..5 {
            if stop.load(Ordering::Acquire) {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn query_session_active() -> Option<bool> {
    futures_lite::future::block_on(futures_lite::future::race(
        async {
            let conn = zbus::Connection::system().await.ok()?;
            let manager = zbus::Proxy::new(
                &conn,
                "org.freedesktop.login1",
                "/org/freedesktop/login1",
                "org.freedesktop.login1.Manager",
            )
            .await
            .ok()?;
            if manager
                .get_property::<bool>("PreparingForSleep")
                .await
                .ok()?
            {
                return Some(false);
            }
            let session = zbus::Proxy::new(
                &conn,
                "org.freedesktop.login1",
                "/org/freedesktop/login1/session/auto",
                "org.freedesktop.login1.Session",
            )
            .await
            .ok()?;
            Some(
                session.get_property::<bool>("Active").await.ok()?
                    && !session.get_property::<bool>("LockedHint").await.ok()?
                    && !session.get_property::<bool>("Remote").await.ok()?,
            )
        },
        async {
            async_io::Timer::after(Duration::from_millis(600)).await;
            None
        },
    ))
}

fn run_backend_supervisor(stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Acquire) {
        if SESSION_LOCKED.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(250));
            continue;
        }
        RELOAD_BACKEND.store(false, Ordering::Release);
        let caps = LinuxKeyboardHook::capabilities();
        match caps.backend {
            HotkeyBackendKind::XInput2 => run_xinput2_loop(&stop),
            HotkeyBackendKind::Evdev => run_evdev_loop(&stop),
            HotkeyBackendKind::Portal => run_portal_loop(&stop),
            HotkeyBackendKind::CliOnly => {
                for _ in 0..10 {
                    if stop.load(Ordering::Acquire) || RELOAD_BACKEND.load(Ordering::Acquire) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(200));
                }
            }
        }
        if let Ok(mut guard) = HOOK_STATE.lock()
            && let Some(shared) = guard.as_mut()
        {
            shared.sm.reset_pressed_keys();
        }
        if let Ok(mut mods) = CURRENT_PRESSED_MODS.lock() {
            mods.clear();
        }
    }
}

fn fallback_to_cli() {
    if let Ok(mut caps) = CACHED_CAPS.lock()
        && !RELOAD_BACKEND.load(Ordering::Acquire)
    {
        *caps = Some(build_capabilities(
            is_session_wayland(),
            false,
            false,
            false,
            false,
        ));
    }
}

fn run_xinput2_loop(stop: &Arc<AtomicBool>) {
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xinput::{self, ConnectionExt as _, EventMask, XIEventMask};
    use x11rb::rust_connection::RustConnection;

    let Ok((conn, screen_num)) = RustConnection::connect(None) else {
        log_event(LogLevel::Warn, "hotkey", "XInput2 connect failed");
        fallback_to_cli();
        return;
    };
    let root = conn.setup().roots[screen_num].root;
    if conn
        .xinput_xi_query_version(2, 0)
        .ok()
        .and_then(|c| c.reply().ok())
        .is_none()
    {
        log_event(LogLevel::Warn, "hotkey", "XInput2 extension unavailable");
        fallback_to_cli();
        return;
    }

    let mask = XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_KEY_RELEASE;
    let masks = [EventMask {
        deviceid: xinput::Device::ALL_MASTER.into(),
        mask: vec![mask],
    }];
    if conn
        .xinput_xi_select_events(root, &masks)
        .ok()
        .and_then(|c| c.check().ok())
        .is_none()
    {
        fallback_to_cli();
        return;
    }

    let fd = conn.stream().as_raw_fd();
    while !stop.load(Ordering::Acquire)
        && !RELOAD_BACKEND.load(Ordering::Acquire)
        && !SESSION_LOCKED.load(Ordering::Acquire)
    {
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let polled = unsafe { libc::poll(&mut pfd, 1, 50) };
        if polled < 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            break;
        }
        loop {
            match conn.poll_for_event() {
                Ok(Some(Event::XinputRawKeyPress(ev))) => {
                    let evdev_code = ev.detail.saturating_sub(8) as u16;
                    if let Some(vk) = evdev_code_to_vk(evdev_code) {
                        process_vk_event(vk, true, INJECTED_GUARD.load(Ordering::Acquire));
                    }
                }
                Ok(Some(Event::XinputRawKeyRelease(ev))) => {
                    let evdev_code = ev.detail.saturating_sub(8) as u16;
                    if let Some(vk) = evdev_code_to_vk(evdev_code) {
                        process_vk_event(vk, false, INJECTED_GUARD.load(Ordering::Acquire));
                    }
                }
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(_) => return,
            }
        }
    }
}

fn run_evdev_loop(stop: &Arc<AtomicBool>) {
    let paths = discover_keyboard_devices();
    let mut files = Vec::new();
    for path in &paths {
        if let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)
            && is_keyboard_device(&file)
        {
            files.push(file);
        }
    }
    if files.is_empty() {
        LinuxKeyboardHook::refresh_capabilities();
        thread::sleep(Duration::from_millis(500));
        return;
    }

    let mut pfds: Vec<libc::pollfd> = files
        .iter()
        .map(|f| libc::pollfd {
            fd: f.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    let ev_size = std::mem::size_of::<LinuxInputEvent>();
    let mut buf = vec![0_u8; ev_size * 16];
    let mut last_rescan = Instant::now();

    while !stop.load(Ordering::Acquire)
        && !RELOAD_BACKEND.load(Ordering::Acquire)
        && !SESSION_LOCKED.load(Ordering::Acquire)
        && EVDEV_ALLOWED.load(Ordering::Acquire)
    {
        let rc = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, 50) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            break;
        }
        if !EVDEV_ALLOWED.load(Ordering::Acquire) || RELOAD_BACKEND.load(Ordering::Acquire) {
            break;
        }
        let mut device_lost = false;
        for (idx, pfd) in pfds.iter().enumerate() {
            if (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                device_lost = true;
                continue;
            }
            if (pfd.revents & libc::POLLIN) == 0 {
                continue;
            }
            loop {
                match files[idx].read(&mut buf) {
                    Ok(n) if n >= ev_size => {
                        for chunk in buf[..n].chunks_exact(ev_size) {
                            let ev: LinuxInputEvent =
                                unsafe { std::ptr::read_unaligned(chunk.as_ptr().cast()) };
                            if ev.type_ != EV_KEY || ev.value == 2 {
                                continue;
                            }
                            if let Some(vk) = evdev_code_to_vk(ev.code) {
                                let is_down = ev.value == 1;
                                process_vk_event(
                                    vk,
                                    is_down,
                                    INJECTED_GUARD.load(Ordering::Acquire),
                                );
                            }
                        }
                    }
                    Ok(_) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => {
                        device_lost = true;
                        break;
                    }
                }
            }
        }
        if device_lost || last_rescan.elapsed() >= Duration::from_secs(1) {
            last_rescan = Instant::now();
            if device_lost || discover_keyboard_devices() != paths {
                drop(files);
                LinuxKeyboardHook::abort_recording();
                emit_direct_command(HotkeyCommand::CancelRecording);
                LinuxKeyboardHook::refresh_capabilities();
                return;
            }
        }
    }
    // Явно закрываем все дескрипторы evdev при выходе/блокировке.
    drop(files);
}

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const DESKTOP: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const TOGGLE_ID: &str = "dictor_toggle";

type PortalResults = std::collections::HashMap<String, zbus::zvariant::OwnedValue>;

async fn portal_response(stream: &mut zbus::MessageStream, request: &str) -> Option<PortalResults> {
    use futures_lite::StreamExt;
    loop {
        let msg = stream.next().await?.ok()?;
        let h = msg.header();
        if h.path()?.as_str() == request
            && h.interface()?.as_str() == "org.freedesktop.portal.Request"
            && h.member()?.as_str() == "Response"
        {
            let (code, values) = msg.body().deserialize::<(u32, PortalResults)>().ok()?;
            return (code == 0).then_some(values);
        }
    }
}

async fn portal_session() -> Option<()> {
    use futures_lite::StreamExt;
    use std::collections::HashMap;
    use zbus::zvariant::{OwnedObjectPath, Value};

    let conn = zbus::Connection::session().await.ok()?;
    let bus = zbus::fdo::DBusProxy::new(&conn).await.ok()?;
    let owner = bus.get_name_owner(PORTAL.try_into().ok()?).await.ok()?;
    let proxy = zbus::Proxy::new(&conn, owner.as_str(), DESKTOP, SHORTCUTS)
        .await
        .ok()?;
    // Subscribe before either call: a fast Response can precede the method reply.
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(owner.as_str())
        .ok()?
        .build();
    let mut stream = zbus::MessageStream::for_match_rule(rule, &conn, Some(32))
        .await
        .ok()?;
    let session = futures_lite::future::race(
        async {
            let options = HashMap::from([
                ("handle_token", Value::from("dictor_create")),
                ("session_handle_token", Value::from("dictor_session")),
            ]);
            let request: OwnedObjectPath = proxy.call("CreateSession", &(options,)).await.ok()?;
            let mut result = portal_response(&mut stream, request.as_str()).await?;
            let path = String::try_from(result.remove("session_handle")?).ok()?;
            let session = OwnedObjectPath::try_from(path).ok()?;
            let shortcuts = [(
                TOGGLE_ID,
                HashMap::from([(
                    "description",
                    Value::from("Диктор: начать или остановить запись"),
                )]),
            )];
            let bind = HashMap::from([("handle_token", Value::from("dictor_bind"))]);
            let request: OwnedObjectPath = proxy
                .call("BindShortcuts", &(&session, shortcuts.as_slice(), "", bind))
                .await
                .ok()?;
            let mut bound = portal_response(&mut stream, request.as_str()).await?;
            let ids = Vec::<(String, PortalResults)>::try_from(bound.remove("shortcuts")?).ok()?;
            ids.iter().any(|(id, _)| id == TOGGLE_ID).then_some(session)
        },
        async {
            async_io::Timer::after(Duration::from_secs(90)).await;
            None
        },
    )
    .await?;
    loop {
        let msg = stream.next().await?.ok()?;
        let h = msg.header();
        if h.path()? == &*session && h.member()?.as_str() == "Closed" {
            return None;
        }
        if h.path()?.as_str() == DESKTOP
            && h.interface()?.as_str() == SHORTCUTS
            && h.member()?.as_str() == "Activated"
            && let Ok((path, id, _, _)) = msg
                .body()
                .deserialize::<(OwnedObjectPath, String, u64, PortalResults)>()
            && path == session
            && id == TOGGLE_ID
            && !session_locked()
        {
            PORTAL_TOGGLE.store(true, Ordering::Release);
        }
    }
}

fn run_portal_loop(stop: &Arc<AtomicBool>) {
    // Dropping the dedicated connection closes its portal session, including pending prompts.
    let result =
        futures_lite::future::block_on(futures_lite::future::race(portal_session(), async {
            while !stop.load(Ordering::Acquire)
                && !RELOAD_BACKEND.load(Ordering::Acquire)
                && !session_locked()
            {
                async_io::Timer::after(Duration::from_millis(100)).await;
            }
            Some(())
        }));
    if result.is_none() {
        fallback_to_cli();
    }
}

/// Убеждается, что путь не выходит за рамки `/dev/input/event*`.
#[allow(dead_code)]
pub fn is_valid_evdev_event_path(path: &Path) -> bool {
    path.parent() == Some(Path::new("/dev/input"))
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("event") && n[5..].bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::binding::VK_LCONTROL;

    #[test]
    fn backend_selection_does_not_trust_display_on_wayland() {
        assert_eq!(
            select_hotkey_backend(true, true, false, false),
            HotkeyBackendKind::CliOnly
        );
        assert_eq!(
            select_hotkey_backend(true, true, false, true),
            HotkeyBackendKind::Portal
        );
        assert_eq!(
            select_hotkey_backend(true, true, true, true),
            HotkeyBackendKind::Evdev
        );
        assert_eq!(
            select_hotkey_backend(false, true, false, false),
            HotkeyBackendKind::XInput2
        );
    }

    #[test]
    fn capabilities_reflect_honest_limitations() {
        let portal = build_capabilities(true, false, false, false, true);
        assert!(!portal.supports_hold);
        assert!(!portal.supports_esc_cancel);
        assert!(!portal.supports_modifier_only);

        let cli = build_capabilities(true, true, false, false, false);
        assert_eq!(cli.backend, HotkeyBackendKind::CliOnly);
        assert!(!cli.supports_hold);

        let x11 = build_capabilities(false, true, false, false, false);
        assert!(x11.supports_hold && x11.supports_esc_cancel && x11.supports_modifier_only);
    }

    #[test]
    fn state_machine_threshold_boundaries_and_modes() {
        let binding = HotkeyBinding {
            modifiers: vec![
                crate::hotkey::binding::ModifierKey::LCtrl,
                crate::hotkey::binding::ModifierKey::LWin,
            ],
            key: None,
        };
        // 299 мс -> hands-free, 300/301 мс -> push-to-talk (равенство = удержание).
        for (elapsed, expected_stop_on_release) in [(299_u64, false), (300, true), (301, true)] {
            let mut sm = HotkeyStateMachine::new(binding.clone(), TriggerMode::Hybrid, 300);
            assert_eq!(
                sm.on_key(KeyInputEvent {
                    vk: VK_LCONTROL,
                    is_down: true,
                    is_injected: false,
                    now_ms: 0,
                })
                .command,
                None
            );
            assert_eq!(
                sm.on_key(KeyInputEvent {
                    vk: VK_LWIN,
                    is_down: true,
                    is_injected: false,
                    now_ms: 10,
                })
                .command,
                Some(HotkeyCommand::StartRecording)
            );
            // Автоповтор игнорируется.
            assert_eq!(
                sm.on_key(KeyInputEvent {
                    vk: VK_LWIN,
                    is_down: true,
                    is_injected: false,
                    now_ms: 50,
                })
                .command,
                None
            );
            sm.on_tick(10 + elapsed);
            let rel = sm.on_key(KeyInputEvent {
                vk: VK_LWIN,
                is_down: false,
                is_injected: false,
                now_ms: 10 + elapsed,
            });
            assert_eq!(
                rel.command == Some(HotkeyCommand::StopAndFinalize),
                expected_stop_on_release,
                "elapsed={elapsed}"
            );
        }
    }

    #[test]
    fn input_event_struct_matches_linux_x86_64_abi() {
        assert_eq!(std::mem::size_of::<LinuxInputEvent>(), 24);
    }

    #[test]
    fn evdev_path_filter_is_strict() {
        assert!(is_valid_evdev_event_path(Path::new("/dev/input/event0")));
        assert!(is_valid_evdev_event_path(Path::new("/dev/input/event12")));
        assert!(!is_valid_evdev_event_path(Path::new("/dev/input/mouse0")));
        assert!(!is_valid_evdev_event_path(Path::new(
            "/dev/input/../uinput"
        )));
    }
}
