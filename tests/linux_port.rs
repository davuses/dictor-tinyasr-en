use tinyasr_desktop::storage::config::{LanguageMode, UserConfig};
use tinyasr_desktop::storage::history::HistoryStore;

#[cfg(target_os = "linux")]
#[test]
fn linux_fallback_matrix_never_claims_full_mode_without_capabilities() {
    use tinyasr_desktop::hotkey::linux::{HotkeyBackendKind, build_capabilities};
    use tinyasr_desktop::ui::linux::overlay::{OverlayBackend, select_overlay_backend};

    // Wayland с выставленным DISPLAY, но без evdev и без портала -> только CLI.
    let cli = build_capabilities(true, true, false, false, false);
    assert_eq!(cli.backend, HotkeyBackendKind::CliOnly);
    assert!(!cli.supports_hold);
    assert!(!cli.supports_esc_cancel);
    assert!(!cli.supports_modifier_only);

    // Wayland с порталом -> нет ложной поддержки удержания и Esc.
    let portal = build_capabilities(true, false, false, false, true);
    assert_eq!(portal.backend, HotkeyBackendKind::Portal);
    assert!(!portal.supports_hold);
    assert!(!portal.supports_esc_cancel);

    // Wayland с evdev, но без uinput -> клавиатура есть, автовставки нет.
    let evdev_only = build_capabilities(true, false, true, false, false);
    assert_eq!(evdev_only.backend, HotkeyBackendKind::Evdev);
    assert!(evdev_only.supports_hold);
    assert!(!evdev_only.has_uinput_access);

    // Панель: при отсутствии layer-shell, X11 и уведомлений честно возвращается Unavailable.
    assert_eq!(
        select_overlay_backend(false, false, false),
        OverlayBackend::Unavailable
    );
    assert_eq!(
        select_overlay_backend(false, false, true),
        OverlayBackend::NotificationOnly
    );
    assert_eq!(
        select_overlay_backend(false, true, true),
        OverlayBackend::X11Popup
    );
    assert_eq!(
        select_overlay_backend(true, true, true),
        OverlayBackend::LayerShell
    );
}

#[test]
fn history_respects_10_item_cap_and_config_preserves_language_modes() {
    let mut history = HistoryStore::default();
    for i in 0..11 {
        history.push_phrase(&format!("Фраза номер {i}"), Some("ru".to_string()));
    }
    assert_eq!(history.items.len(), 10);
    assert_eq!(history.items[0].text, "Фраза номер 10");
    assert!(!history.items.iter().any(|x| x.text == "Фраза номер 0"));

    #[cfg(windows)]
    let modes = LanguageMode::WINDOWS;
    #[cfg(not(windows))]
    let modes = LanguageMode::all();
    for mode in modes {
        let cfg = UserConfig {
            language_mode: mode,
            persist_history: false,
            hold_threshold_ms: 9999,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(cfg.language_mode, mode);
        assert!(!cfg.persist_history);
        assert_eq!(cfg.hold_threshold_ms, 1000);
    }

    let low = UserConfig {
        hold_threshold_ms: 10,
        ..Default::default()
    }
    .sanitized();
    assert_eq!(low.hold_threshold_ms, 150);
}

#[cfg(target_os = "linux")]
#[test]
fn linux_default_hotkey_is_ctrl_super_and_autostart_escapes_special_chars() {
    use std::path::Path;
    use tinyasr_desktop::hotkey::binding::HotkeyBinding;
    use tinyasr_desktop::storage::autostart::build_linux_desktop_entry;

    let binding = HotkeyBinding::default();
    assert!(binding.is_valid());
    assert_eq!(binding.display_label(), "Ctrl + Super");

    let entry = build_linux_desktop_entry(Path::new("/opt/Мой Диктор/dictor 100%"));
    assert!(entry.contains("Exec=\"/opt/Мой Диктор/dictor 100%%\""));
}

#[cfg(target_os = "linux")]
#[test]
fn linux_import_write_never_overwrites_existing_txt() {
    use tinyasr_desktop::ui::linux::import::write_new_utf8_txt;

    let dir = std::env::temp_dir().join(format!("dictor-import-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("result.txt");

    write_new_utf8_txt(&target, "Первая запись").unwrap();
    assert!(write_new_utf8_txt(&target, "Вторая запись").is_err());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "Первая запись");

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires an isolated graphical session (CI: xvfb-run)"]
fn gtk_settings_and_ipc_smoke() {
    use std::fs;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let dir = std::env::temp_dir().join(format!("dictor-gtk-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let profile = dir.join("TinyASR Desktop");
    fs::create_dir(&profile).unwrap();
    fs::write(
        profile.join("config.json"),
        r#"{"auto_check_updates":false,"first_run_completed":false,"language_mode":"en"}"#,
    )
    .unwrap();
    let command = || {
        let bin = std::env::var_os("DICTOR_SMOKE_BIN")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_dictor").into());
        let mut cmd = Command::new(bin);
        for key in [
            "HOME",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
            "XDG_RUNTIME_DIR",
            "XDG_CACHE_HOME",
        ] {
            cmd.env(key, &dir);
        }
        cmd.env("GTK_A11Y", "none")
            .env("GSK_RENDERER", "cairo")
            .env("DBUS_SYSTEM_BUS_ADDRESS", "unix:path=/nonexistent");
        cmd
    };
    let mut child = command().arg("--settings").spawn().unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            assert!(child.try_wait().unwrap().is_none(), "GTK exited at startup");
            assert!(Instant::now() < deadline, "GTK did not accept IPC");
            if dir.join("dictor.sock").exists()
                && command()
                    .arg("--settings")
                    .stderr(Stdio::null())
                    .status()
                    .unwrap()
                    .success()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(
            fs::metadata(&profile).unwrap().permissions().mode() & 0o777,
            0o700
        );
        for (flag, code) in [("--bak", 2), ("--settings", 0), ("--cancel", 0)] {
            assert_eq!(
                command()
                    .arg(flag)
                    .stderr(Stdio::null())
                    .status()
                    .unwrap()
                    .code(),
                Some(code)
            );
        }
        let denied = command()
            .arg("--start")
            .env("XDG_DATA_HOME", dir.join("other-profile"))
            .output()
            .unwrap();
        assert_eq!(denied.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&denied.stderr).contains("denied"));
        assert!(child.try_wait().unwrap().is_none());
    }));
    let _ = child.kill();
    let _ = child.wait();
    fs::remove_dir_all(dir).unwrap();
    if let Err(err) = result {
        std::panic::resume_unwind(err);
    }

    use tinyasr_desktop::ui::linux::{WakeHandle, import::ImportWindow};
    gtk4::init().unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let import = ImportWindow::create(tx, WakeHandle).unwrap();
    for lang in [LanguageMode::En, LanguageMode::Ru, LanguageMode::Auto] {
        import.show(lang);
        assert_eq!(import.language(), lang);
    }
}
