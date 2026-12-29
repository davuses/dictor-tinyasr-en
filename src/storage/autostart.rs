use std::env;
use std::io;

#[cfg(target_os = "windows")]
pub fn sync_autostart(enabled: bool) -> io::Result<()> {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, RegCloseKey, RegDeleteValueW,
        RegOpenKeyExW, RegSetValueExW,
    };
    use windows::core::PCWSTR;

    const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const VALUE_NAME: &str = "TinyASRDesktop";

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let subkey_w = to_wide_null(RUN_SUBKEY);
    let val_name_w = to_wide_null(VALUE_NAME);

    unsafe {
        let mut hkey = Default::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            Some(0),
            KEY_WRITE | KEY_READ,
            &mut hkey,
        );
        if status.is_err() {
            return Err(io::Error::other(format!(
                "Не удалось открыть ключ реестра автозапуска: {status:?}"
            )));
        }

        let res = if enabled {
            let exe = env::current_exe()?;
            let quoted = format!("\"{}\"", exe.display());
            let data_w = to_wide_null(&quoted);
            let bytes = std::slice::from_raw_parts(
                data_w.as_ptr() as *const u8,
                data_w.len() * std::mem::size_of::<u16>(),
            );
            let set_st = RegSetValueExW(
                hkey,
                PCWSTR(val_name_w.as_ptr()),
                Some(0),
                REG_SZ,
                Some(bytes),
            );
            if set_st.is_err() {
                Err(io::Error::other(format!(
                    "Ошибка записи значения автозапуска: {set_st:?}"
                )))
            } else {
                Ok(())
            }
        } else {
            let del_st = RegDeleteValueW(hkey, PCWSTR(val_name_w.as_ptr()));
            // ERROR_FILE_NOT_FOUND (2) при отключении уже отсутствующего ключа — норма.
            if del_st.is_ok() || del_st.0 == 2 {
                Ok(())
            } else {
                Err(io::Error::other(format!(
                    "Ошибка удаления значения автозапуска: {del_st:?}"
                )))
            }
        };

        let _ = RegCloseKey(hkey);
        res
    }
}

#[cfg(target_os = "macos")]
const LAUNCH_AGENT_LABEL: &str = "com.tinyasr.dictor";

#[cfg(any(target_os = "macos", test))]
fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(any(target_os = "macos", test))]
pub fn build_launch_agent_plist(exe_path: &std::path::Path) -> String {
    let escaped = escape_xml(&exe_path.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>com.tinyasr.dictor</string>
	<key>ProgramArguments</key>
	<array>
		<string>{escaped}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<false/>
</dict>
</plist>
"#
    )
}

/// Синхронизирует `~/Library/LaunchAgents/com.tinyasr.dictor.plist` для автозапуска при входе в macOS.
#[cfg(target_os = "macos")]
pub fn sync_autostart(enabled: bool) -> io::Result<()> {
    use std::fs;
    use std::path::PathBuf;

    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
    let plist_path = home
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{LAUNCH_AGENT_LABEL}.plist"));

    if enabled {
        let exe = env::current_exe()?;
        let content = build_launch_agent_plist(&exe);
        crate::storage::paths::atomic_write(&plist_path, content.as_bytes())
    } else {
        match fs::remove_file(&plist_path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

#[cfg(any(target_os = "linux", test))]
pub fn escape_desktop_exec_arg(arg: &str) -> String {
    // По спецификации XDG Desktop Entry: внутри двойных кавычек экранируются \ " ` $ и удваивается %.
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    for ch in arg.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '`' => out.push_str("\\`"),
            '$' => out.push_str("\\$"),
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

#[cfg(any(target_os = "linux", test))]
pub fn build_linux_desktop_entry(exec_path: &std::path::Path) -> String {
    // The key-file reader unescapes backslashes once before Exec is parsed.
    let escaped = escape_desktop_exec_arg(&exec_path.to_string_lossy()).replace('\\', "\\\\");
    format!(
        "[Desktop Entry]\n\
Type=Application\n\
Version=1.0\n\
Name=Dictor\n\
Name[ru]=Диктор\n\
Comment=Offline speech-to-text dictation (tinyasr + Silero VAD)\n\
Exec={escaped}\n\
Icon=dictor\n\
Terminal=false\n\
StartupNotify=false\n\
Categories=AudioVideo;Utility;Accessibility;\n\
X-GNOME-Autostart-enabled=true\n"
    )
}

#[cfg(target_os = "linux")]
pub fn sync_autostart(enabled: bool) -> io::Result<()> {
    use std::fs;
    use std::path::PathBuf;

    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME/XDG_CONFIG_HOME не задан"))?;
    let desktop_path = base.join("autostart").join("dictor.desktop");

    if enabled {
        let exe = env::current_exe()?;
        let effective = crate::update::linux_install_path(&exe)
            .ok_or_else(|| io::Error::other("Не удалось подтвердить постоянный путь AppImage"))?;
        if effective.to_str().is_none_or(|s| s.contains(['\n', '\r'])) {
            return Err(io::Error::other("Недопустимый путь для автозапуска"));
        }
        let content = build_linux_desktop_entry(&effective);
        crate::storage::paths::atomic_write(&desktop_path, content.as_bytes())
    } else {
        match fs::remove_file(&desktop_path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub fn sync_autostart(_enabled: bool) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn builds_valid_launch_agent_plist() {
        let plist = build_launch_agent_plist(Path::new(
            "/Applications/Dictor & Co.app/Contents/MacOS/dictor",
        ));
        assert!(plist.contains("<string>com.tinyasr.dictor</string>"));
        assert!(
            plist.contains(
                "<string>/Applications/Dictor &amp; Co.app/Contents/MacOS/dictor</string>"
            )
        );
        assert!(plist.contains("<key>RunAtLoad</key>\n\t<true/>"));
    }

    #[test]
    fn escapes_linux_desktop_exec_and_handles_spaces_quotes_percent() {
        let path = Path::new("/home/пользователь/Мои программы/Dictor \"100%\" $test/dictor");
        let entry = build_linux_desktop_entry(path);
        assert!(entry.contains(
            r#"Exec="/home/пользователь/Мои программы/Dictor \\"100%%\\" \\$test/dictor""#
        ));
        assert!(entry.contains("X-GNOME-Autostart-enabled=true"));
    }

    #[test]
    fn ignores_ephemeral_appimage_mount_path() {
        let exe = Path::new("/tmp/.mount_Dictor123/usr/bin/dictor");
        let image = std::ffi::OsStr::new("/tmp/.mount_Dictor123/AppRun");
        assert!(crate::update::resolve_linux_install_path(exe, false, Some(image)).is_none());
    }
}
