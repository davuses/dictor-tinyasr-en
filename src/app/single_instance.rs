#[cfg(target_os = "windows")]
mod imp {
    use std::thread;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LPARAM, WPARAM,
    };
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW,
    };
    use windows::core::PCWSTR;

    use crate::ui::WM_APP_SHOW_SETTINGS;

    pub const CONTROLLER_WINDOW_CLASS: &str = "TinyASRDesktopControllerWnd";

    pub struct SingleInstanceGuard {
        handle: HANDLE,
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if !self.handle.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }

    fn wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub enum InstanceCheck {
        Primary(SingleInstanceGuard),
        AlreadyRunning,
    }

    /// Проверяет, запущен ли уже экземпляр приложения; при наличии — просит его показать окно настроек.
    pub fn acquire_or_notify_existing() -> Result<InstanceCheck, String> {
        let name = wide_null("Local\\TinyASRDesktopSingleInstance");
        unsafe {
            let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr()))
                .map_err(|error| format!("Could not check whether Dictor is running. {error}"))?;

            if GetLastError() == ERROR_ALREADY_EXISTS {
                let class_w = wide_null(CONTROLLER_WINDOW_CLASS);
                let deadline = Instant::now() + Duration::from_secs(2);
                while Instant::now() < deadline {
                    if let Ok(hwnd) = FindWindowW(PCWSTR(class_w.as_ptr()), None) {
                        let mut pid = 0;
                        GetWindowThreadProcessId(hwnd, Some(&mut pid));
                        if pid != 0 {
                            let _ = AllowSetForegroundWindow(pid);
                        }
                        let _ = PostMessageW(Some(hwnd), WM_APP_SHOW_SETTINGS, WPARAM(0), LPARAM(0));
                        break;
                    }
                    thread::sleep(Duration::from_millis(40));
                }
                let _ = CloseHandle(handle);
                return Ok(InstanceCheck::AlreadyRunning);
            }

            Ok(InstanceCheck::Primary(SingleInstanceGuard { handle }))
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::fs::{self, File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use crate::storage::paths;

    static SHOW_SETTINGS_CB: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);

    pub struct SingleInstanceGuard {
        _lock_file: File,
        sock_path: PathBuf,
        stop: Arc<AtomicBool>,
        join: Option<JoinHandle<()>>,
    }

    impl SingleInstanceGuard {
        /// Регистрирует обработчик активации настроек от повторного запуска приложения.
        pub fn set_show_settings_handler(&self, handler: Arc<dyn Fn() + Send + Sync>) {
            if let Ok(mut guard) = SHOW_SETTINGS_CB.lock() {
                *guard = Some(handler);
            }
        }
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            let _ = UnixStream::connect(&self.sock_path);
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
            let _ = fs::remove_file(&self.sock_path);
            if let Ok(mut guard) = SHOW_SETTINGS_CB.lock() {
                *guard = None;
            }
        }
    }

    pub enum InstanceCheck {
        Primary(SingleInstanceGuard),
        AlreadyRunning,
    }

    /// Проверяет, запущен ли уже экземпляр приложения; при наличии — просит его показать окно настроек.
    pub fn acquire_or_notify_existing() -> Result<InstanceCheck, String> {
        let dir = paths::app_data_dir()
            .map_err(|e| format!("Could not locate the data folder: {e}"))?;
        fs::create_dir_all(&dir)
            .map_err(|e| format!("Could not create the data folder: {e}"))?;

        let lock_path = dir.join("dictor.lock");
        let sock_path = dir.join("dictor.sock");

        let lock_file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|e| format!("Could not open the lock file: {e}"))?;

        let rc = unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
                if let Ok(mut stream) = UnixStream::connect(&sock_path) {
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(300)));
                    let _ = stream.write_all(b"SHOW_SETTINGS\n");
                }
                return Ok(InstanceCheck::AlreadyRunning);
            }
            return Err(format!("Could not check whether Dictor is running: {err}"));
        }

        let _ = fs::remove_file(&sock_path);
        let listener = UnixListener::bind(&sock_path)
            .map_err(|e| format!("Не удалось создать IPC-сокет: {e}"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = stop.clone();

        let join = thread::Builder::new()
            .name("single-instance-ipc".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    if stop_clone.load(Ordering::Acquire) {
                        break;
                    }
                    let mut stream = stream;
                    let mut buf = [0_u8; 32];
                    if let Ok(n) = stream.read(&mut buf)
                        && std::str::from_utf8(&buf[..n]).is_ok_and(|s| s.contains("SHOW_SETTINGS"))
                        && let Ok(guard) = SHOW_SETTINGS_CB.lock()
                        && let Some(cb) = guard.as_ref()
                    {
                        cb();
                    }
                }
            })
            .map_err(|e| format!("Не удалось запустить поток IPC: {e}"))?;

        Ok(InstanceCheck::Primary(SingleInstanceGuard {
            _lock_file: lock_file,
            sock_path,
            stop,
            join: Some(join),
        }))
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::ffi::OsStr;
    use std::fs::{self, File, OpenOptions};
    use std::io::{BufRead, BufReader, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use crate::storage::paths;

    use std::io::Read;
    const MAX_UNIX_SOCK_PATH: usize = 104;
    const IPC_IO_TIMEOUT: Duration = Duration::from_secs(2);
    const MAX_IPC_LINE_BYTES: usize = 32;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum IpcCommand {
        Start,
        Stop,
        Toggle,
        Cancel,
        Settings,
    }

    impl IpcCommand {
        pub fn as_wire(self) -> &'static str {
            match self {
                Self::Start => "start",
                Self::Stop => "stop",
                Self::Toggle => "toggle",
                Self::Cancel => "cancel",
                Self::Settings => "settings",
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum IpcReply {
        Ok,
        Busy,
        Denied,
        Invalid,
    }

    impl IpcReply {
        pub fn as_wire(self) -> &'static str {
            match self {
                Self::Ok => "ok",
                Self::Busy => "busy",
                Self::Denied => "denied",
                Self::Invalid => "invalid",
            }
        }
    }

    /// Разбирает одну ASCII-команду IPC (без пробелов/путей/текста, <= 32 байт).
    pub fn parse_ipc_command(raw: &[u8]) -> Option<IpcCommand> {
        if raw.is_empty() || raw.len() > MAX_IPC_LINE_BYTES {
            return None;
        }
        let s = std::str::from_utf8(raw).ok()?;
        let line = s.strip_suffix('\n')?;
        if line.bytes().any(|b| !b.is_ascii_lowercase()) {
            return None;
        }
        match line {
            "start" => Some(IpcCommand::Start),
            "stop" => Some(IpcCommand::Stop),
            "toggle" => Some(IpcCommand::Toggle),
            "cancel" => Some(IpcCommand::Cancel),
            "settings" => Some(IpcCommand::Settings),
            _ => None,
        }
    }

    pub fn parse_ipc_reply(raw: &str) -> IpcReply {
        match raw {
            "ok\n" => IpcReply::Ok,
            "busy\n" => IpcReply::Busy,
            "denied\n" => IpcReply::Denied,
            _ => IpcReply::Invalid,
        }
    }

    pub fn path_fits_unix_socket(path: &Path) -> bool {
        path.as_os_str().as_bytes().len() < MAX_UNIX_SOCK_PATH
    }

    /// Проверяет, что каталог существует, не является симлинком, принадлежит UID и имеет права `0700`.
    pub fn verify_private_dir(path: &Path, expected_uid: u32) -> Result<(), String> {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(path)
            .map_err(|e| format!("Не удалось проверить каталог сокета: {e}"))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err("Каталог сокета не является обычной директорией".into());
        }
        if meta.uid() != expected_uid {
            return Err("Каталог сокета принадлежит другому пользователю".into());
        }
        let mode = meta.permissions().mode() & 0o777;
        if mode != 0o700 {
            return Err(format!("Небезопасные права каталога сокета: {mode:o}"));
        }
        Ok(())
    }

    fn current_euid() -> u32 {
        unsafe { libc::geteuid() }
    }

    fn ensure_private_dir(path: &Path, uid: u32) -> Result<(), String> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(path)
            .map_err(|e| format!("Не удалось создать приватный каталог сокета: {e}"))?;
        verify_private_dir(path, uid)
    }

    /// Выбирает безопасный путь Unix-сокета в пределах `SUN_LEN`.
    pub fn resolve_socket_path(
        xdg_runtime_dir: Option<&OsStr>,
        app_data_dir: &Path,
        uid: u32,
    ) -> Result<PathBuf, String> {
        if let Some(rt) = xdg_runtime_dir
            && !rt.is_empty()
        {
            let rt_dir = PathBuf::from(rt);
            if rt_dir.is_absolute() && verify_private_dir(&rt_dir, uid).is_ok() {
                let candidate = rt_dir.join("dictor.sock");
                if path_fits_unix_socket(&candidate) {
                    return Ok(candidate);
                }
            }
        }

        let profile_sock = app_data_dir.join("dictor.sock");
        if path_fits_unix_socket(&profile_sock)
            && verify_private_dir(app_data_dir, uid).is_ok()
        {
            return Ok(profile_sock);
        }

        let fallback_dir = PathBuf::from(format!("/tmp/dictor-{uid}"));
        ensure_private_dir(&fallback_dir, uid)?;
        let fallback = fallback_dir.join("dictor.sock");
        if path_fits_unix_socket(&fallback) {
            Ok(fallback)
        } else {
            Err("Путь IPC-сокета превышает ограничение Unix-домена".into())
        }
    }

    /// Проверяет UID собеседника через `SO_PEERCRED`.
    fn verify_peer_uid(stream: &UnixStream, expected_uid: u32) -> bool {
        let mut cred = libc::ucred {
            pid: 0,
            uid: u32::MAX,
            gid: u32::MAX,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let rc = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut len,
            )
        };
        rc == 0 && cred.uid == expected_uid
    }

    type CmdHandler = Arc<dyn Fn(IpcCommand) -> IpcReply + Send + Sync>;
    static COMMAND_CB: Mutex<Option<CmdHandler>> = Mutex::new(None);

    pub struct SingleInstanceGuard {
        _lock_file: File,
        sock_path: PathBuf,
        stop: Arc<AtomicBool>,
        join: Option<JoinHandle<()>>,
    }

    impl SingleInstanceGuard {
        pub fn set_command_handler(&self, handler: CmdHandler) {
            if let Ok(mut guard) = COMMAND_CB.lock() {
                *guard = Some(handler);
            }
        }

        pub fn set_show_settings_handler(&self, handler: Arc<dyn Fn() + Send + Sync>) {
            self.set_command_handler(Arc::new(move |cmd| {
                if cmd == IpcCommand::Settings {
                    handler();
                    IpcReply::Ok
                } else {
                    IpcReply::Busy
                }
            }));
        }

        pub fn socket_path(&self) -> &Path {
            &self.sock_path
        }
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            let _ = UnixStream::connect(&self.sock_path);
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
            let _ = fs::remove_file(&self.sock_path);
            if let Ok(mut guard) = COMMAND_CB.lock() {
                *guard = None;
            }
        }
    }

    pub enum InstanceCheck {
        Primary(SingleInstanceGuard),
        AlreadyRunning,
    }

    pub enum LinuxInstanceResult {
        Primary(SingleInstanceGuard),
        Replied(IpcReply),
        NoPrimary,
    }

    pub fn acquire_or_notify_existing() -> Result<InstanceCheck, String> {
        match acquire_or_send_command(IpcCommand::Settings, true)? {
            LinuxInstanceResult::Primary(guard) => Ok(InstanceCheck::Primary(guard)),
            LinuxInstanceResult::Replied(_) | LinuxInstanceResult::NoPrimary => {
                Ok(InstanceCheck::AlreadyRunning)
            }
        }
    }

    /// Проверяет первичный процесс и отправляет IPC-команду; при `spawn_if_absent = false` не создаёт lock.
    pub fn acquire_or_send_command(
        cmd: IpcCommand,
        spawn_if_absent: bool,
    ) -> Result<LinuxInstanceResult, String> {
        let dir = paths::app_data_dir()
            .map_err(|e| format!("Could not locate the data folder: {e}"))?;
        let uid = current_euid();
        // Upgrade profiles created with the default 0755 umask, without following links.
        if let Ok(profile) = OpenOptions::new().read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(&dir) {
            use std::os::unix::fs::MetadataExt;
            if profile.metadata().is_ok_and(|m| m.uid() == uid && m.mode() & 0o077 != 0) {
                profile.set_permissions(fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
            }
        }
        ensure_private_dir(&dir, uid)?;
        let sock_path = resolve_socket_path(std::env::var_os("XDG_RUNTIME_DIR").as_deref(), &dir, uid)?;

        let lock_path = sock_path.with_extension("lock");
        let lock_file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&lock_path)
            .map_err(|e| format!("Could not open the lock file: {e}"))?;

        let rc = unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
                let reply = send_ipc_with_retry(&sock_path, cmd, uid)?;
                return Ok(LinuxInstanceResult::Replied(reply));
            }
            return Err(format!("Could not check whether Dictor is running: {err}"));
        }

        if !spawn_if_absent {
            return Ok(LinuxInstanceResult::NoPrimary);
        }

        let guard = bind_primary_socket(lock_file, sock_path, uid)?;
        Ok(LinuxInstanceResult::Primary(guard))
    }

    pub fn bind_primary_socket(
        lock_file: File,
        sock_path: PathBuf,
        uid: u32,
    ) -> Result<SingleInstanceGuard, String> {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        if let Ok(meta) = fs::symlink_metadata(&sock_path) {
            if meta.uid() != uid || !meta.file_type().is_socket() {
                return Err("Целевой путь сокета занят чужим или несокетным объектом".into());
            }
            match UnixStream::connect(&sock_path) {
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                    fs::remove_file(&sock_path).map_err(|e| e.to_string())?;
                }
                _ => return Err("Сокет занят или его состояние не удалось проверить".into()),
            }
        }

        let listener = UnixListener::bind(&sock_path)
            .map_err(|e| format!("Не удалось создать IPC-сокет: {e}"))?;
        if let Err(err) = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600)) {
            let _ = fs::remove_file(&sock_path);
            return Err(format!("Не удалось ограничить права IPC-сокета: {err}"));
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = stop.clone();

        let join = thread::Builder::new()
            .name("single-instance-ipc".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    if stop_clone.load(Ordering::Acquire) {
                        break;
                    }
                    if !verify_peer_uid(&stream, uid) {
                        continue;
                    }
                    let _ = stream.set_read_timeout(Some(IPC_IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(IPC_IO_TIMEOUT));
                    let mut reader = BufReader::new(&stream).take(MAX_IPC_LINE_BYTES as u64 + 1);
                    let mut line = String::new();
                    let Ok(n) = reader.read_line(&mut line) else {
                        continue;
                    };
                    if n == 0 || n > MAX_IPC_LINE_BYTES {
                        let mut writer = &stream;
                        let _ = writer.write_all(b"invalid\n");
                        continue;
                    }
                    let reply = match parse_ipc_command(line.as_bytes()) {
                        Some(cmd) => {
                            if let Ok(guard) = COMMAND_CB.lock()
                                && let Some(cb) = guard.as_ref()
                            {
                                let cb = cb.clone();
                                drop(guard);
                                cb(cmd)
                            } else {
                                IpcReply::Busy
                            }
                        }
                        None => IpcReply::Invalid,
                    };
                    let mut writer = &stream;
                    let _ = writer.write_all(reply.as_wire().as_bytes());
                    let _ = writer.write_all(b"\n");
                    let _ = writer.flush();
                }
            })
            .map_err(|e| format!("Не удалось запустить поток IPC: {e}"))?;

        Ok(SingleInstanceGuard {
            _lock_file: lock_file,
            sock_path,
            stop,
            join: Some(join),
        })
    }

    pub fn send_ipc_with_retry(
        sock_path: &Path,
        cmd: IpcCommand,
        expected_uid: u32,
    ) -> Result<IpcReply, String> {
        let deadline = Instant::now() + IPC_IO_TIMEOUT;
        loop {
            match UnixStream::connect(sock_path) {
                Ok(mut stream) => {
                    if !verify_peer_uid(&stream, expected_uid) {
                        return Err("IPC-сокет принадлежит другому пользователю".into());
                    }
                    let _ = stream.set_read_timeout(Some(IPC_IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(IPC_IO_TIMEOUT));
                    stream
                        .write_all(format!("{}\n", cmd.as_wire()).as_bytes())
                        .map_err(|e| format!("Не удалось отправить команду: {e}"))?;
                    let _ = stream.flush();
                    let mut reader = BufReader::new(stream).take(MAX_IPC_LINE_BYTES as u64 + 1);
                    let mut reply = String::new();
                    reader
                        .read_line(&mut reply)
                        .map_err(|e| format!("Нет ответа от работающего Диктора: {e}"))?;
                    return Ok(parse_ipc_reply(&reply));
                }
                Err(err) if Instant::now() < deadline => {
                    let _ = err;
                    thread::sleep(Duration::from_millis(40));
                }
                Err(err) => {
                    return Err(format!("Не удалось подключиться к работающему Диктору: {err}"));
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_only_allowed_ascii_ipc_commands() {
            assert_eq!(parse_ipc_command(b"start\n"), Some(IpcCommand::Start));
            assert_eq!(parse_ipc_command(b"stop\n"), Some(IpcCommand::Stop));
            assert_eq!(parse_ipc_command(b"toggle\n"), Some(IpcCommand::Toggle));
            assert_eq!(parse_ipc_command(b"cancel\n"), Some(IpcCommand::Cancel));
            assert_eq!(parse_ipc_command(b"settings\n"), Some(IpcCommand::Settings));
            assert_eq!(parse_ipc_command(b"settings"), None);
            assert_eq!(parse_ipc_command(b"SHOW_SETTINGS\n"), None);
            assert_eq!(parse_ipc_command(b"start /etc/passwd\n"), None);
            assert_eq!(parse_ipc_command(b"apply-update\n"), None);
            assert_eq!(parse_ipc_command(b""), None);
            assert_eq!(parse_ipc_command(&[b'a'; 33]), None);
        }

        #[test]
        fn socket_path_falls_back_when_paths_are_too_long() {
            let uid = current_euid();
            let long_rt = format!("/tmp/{}", "x".repeat(120));
            let long_profile = PathBuf::from(format!("/tmp/{}", "p".repeat(120)));
            let resolved = resolve_socket_path(Some(OsStr::new(&long_rt)), &long_profile, uid)
                .expect("fallback socket path");
            assert!(path_fits_unix_socket(&resolved));
            assert_eq!(resolved, PathBuf::from(format!("/tmp/dictor-{uid}/dictor.sock")));
        }

        #[test]
        fn ipc_server_roundtrip_and_invalid_command() {
            let uid = current_euid();
            let dir = std::env::temp_dir().join(format!("dictor-ipc-test-{}-{}", std::process::id(), uid));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
            let lock = OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(dir.join("test.lock"))
                .unwrap();
            let sock = dir.join("dictor.sock");
            let guard = bind_primary_socket(lock, sock.clone(), uid).unwrap();
            guard.set_command_handler(Arc::new(|cmd| match cmd {
                IpcCommand::Start => IpcReply::Ok,
                IpcCommand::Toggle => IpcReply::Busy,
                _ => IpcReply::Denied,
            }));
            assert_eq!(send_ipc_with_retry(&sock, IpcCommand::Start, uid).unwrap(), IpcReply::Ok);
            assert_eq!(send_ipc_with_retry(&sock, IpcCommand::Toggle, uid).unwrap(), IpcReply::Busy);
            assert_eq!(send_ipc_with_retry(&sock, IpcCommand::Cancel, uid).unwrap(), IpcReply::Denied);

            let mut raw = UnixStream::connect(&sock).unwrap();
            raw.write_all(b"evil-cmd\n").unwrap();
            let mut reply = String::new();
            BufReader::new(raw).read_line(&mut reply).unwrap();
            assert_eq!(parse_ipc_reply(&reply), IpcReply::Invalid);
            let mut oversized = UnixStream::connect(&sock).unwrap();
            oversized.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
            oversized.write_all(&[b'x'; MAX_IPC_LINE_BYTES + 1]).unwrap();
            reply.clear();
            BufReader::new(oversized).read_line(&mut reply).unwrap();
            assert_eq!(reply, "invalid\n");
            assert_eq!(parse_ipc_reply("ok"), IpcReply::Invalid);
            drop(guard);
            let _ = fs::remove_dir_all(&dir);
        }

        #[test]
        fn stale_non_socket_file_is_not_deleted() {
            let uid = current_euid();
            let dir = std::env::temp_dir().join(format!("dictor-ipc-nonsock-{}-{}", std::process::id(), uid));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
            let lock = OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(dir.join("test.lock"))
                .unwrap();
            let fake_sock = dir.join("dictor.sock");
            fs::write(&fake_sock, b"keep-me").unwrap();
            assert!(bind_primary_socket(lock, fake_sock.clone(), uid).is_err());
            assert!(fake_sock.exists());
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

pub use imp::{InstanceCheck, SingleInstanceGuard, acquire_or_notify_existing};
#[cfg(target_os = "linux")]
pub use imp::{
    IpcCommand, IpcReply, LinuxInstanceResult, acquire_or_send_command, parse_ipc_command,
    resolve_socket_path,
};
#[cfg(target_os = "windows")]
pub use imp::CONTROLLER_WINDOW_CLASS;
