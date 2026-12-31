use std::fs;
use std::path::{Path, PathBuf};

use tinyasr_desktop::storage::config::UserConfig;
use tinyasr_desktop::storage::paths;
use tinyasr_desktop::update::apply::{
    apply_and_verify_with_launcher, cleanup_artifacts, is_dir_writable, swap_file_with_backup,
};
use tinyasr_desktop::update::{
    CHECK_INTERVAL_MS, InstallKind, ReleaseTarget, SemVer, UpdateCliMode, UpdateStatus,
    asset_name_for_linux_install, build_release_target, detect_linux_install_kind, is_check_due,
    parse_cli_mode, parse_release_tag_from_url, parse_semver, parse_sha256sums,
};

fn unique_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "dictor_update_smoke_{label}_{}_{}",
        std::process::id(),
        paths::unix_time_ms()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn applies_update_preserving_custom_filename_and_cleans_up() {
    let root = unique_temp_dir("apply_ok");
    let target_dir = root.join("portable");
    let staging_dir = root.join("staging");
    fs::create_dir_all(&target_dir).unwrap();
    fs::create_dir_all(&staging_dir).unwrap();

    let target = target_dir.join("dictor-portable-custom.exe");
    let bak = target_dir.join("dictor-portable-custom.exe.bak");
    let staged = staging_dir.join("dictor.exe");

    fs::write(&target, b"OLD_BINARY_V020").unwrap();
    fs::write(&staged, b"NEW_BINARY_V030").unwrap();

    let mut launched_seen = false;
    apply_and_verify_with_launcher(&target, &staged, &bak, |launched_path| {
        launched_seen = true;
        assert_eq!(launched_path, target.as_path());
        assert_eq!(fs::read(launched_path).unwrap(), b"NEW_BINARY_V030");
        Ok(())
    })
    .expect("apply update should succeed");

    assert!(launched_seen);
    assert_eq!(fs::read(&target).unwrap(), b"NEW_BINARY_V030");
    assert_eq!(fs::read(&bak).unwrap(), b"OLD_BINARY_V020");

    cleanup_artifacts(&bak, &staging_dir);
    assert!(!bak.exists());
    assert!(!staging_dir.exists());
    assert_eq!(fs::read(&target).unwrap(), b"NEW_BINARY_V030");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn rolls_back_backup_when_new_binary_fails_to_launch() {
    let root = unique_temp_dir("rollback");
    let target_dir = root.join("app");
    let staging_dir = root.join("staging");
    fs::create_dir_all(&target_dir).unwrap();
    fs::create_dir_all(&staging_dir).unwrap();

    let target = target_dir.join("dictor.exe");
    let bak = target_dir.join("dictor.exe.bak");
    let staged = staging_dir.join("dictor.exe");

    fs::write(&target, b"GOOD_PREVIOUS_V020").unwrap();
    fs::write(&staged, b"BROKEN_NEW_V030").unwrap();

    let err = apply_and_verify_with_launcher(&target, &staged, &bak, |launched_path| {
        assert_eq!(fs::read(launched_path).unwrap(), b"BROKEN_NEW_V030");
        Err("Симуляция сбоя старта".into())
    })
    .expect_err("failed launch must return error and roll back");

    assert!(err.contains("restored"));
    assert_eq!(fs::read(&target).unwrap(), b"GOOD_PREVIOUS_V020");
    assert!(!bak.exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn swaps_and_rolls_back_directory_bundle_like_macos_app() {
    let root = unique_temp_dir("bundle");
    let apps_dir = root.join("Applications");
    let staging_dir = root.join("staging");
    let target_bundle = apps_dir.join("Dictor.app");
    let bak_bundle = apps_dir.join(".Dictor.app.bak");
    let staged_bundle = staging_dir.join("Dictor.app");

    fs::create_dir_all(target_bundle.join("Contents/MacOS")).unwrap();
    fs::create_dir_all(staged_bundle.join("Contents/MacOS")).unwrap();
    fs::write(target_bundle.join("Contents/MacOS/dictor"), b"MAC_OLD").unwrap();
    fs::write(staged_bundle.join("Contents/MacOS/dictor"), b"MAC_NEW").unwrap();

    swap_file_with_backup(&target_bundle, &staged_bundle, &bak_bundle).expect("swap bundle");
    assert_eq!(
        fs::read(target_bundle.join("Contents/MacOS/dictor")).unwrap(),
        b"MAC_NEW"
    );
    assert_eq!(
        fs::read(bak_bundle.join("Contents/MacOS/dictor")).unwrap(),
        b"MAC_OLD"
    );

    cleanup_artifacts(&bak_bundle, &staging_dir);
    assert!(!bak_bundle.exists());
    assert!(!staging_dir.exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_policy_and_ui_status_contracts_hold() {
    let root = unique_temp_dir("policy");
    assert!(is_dir_writable(&root));

    let old_cfg: UserConfig =
        serde_json::from_str(r#"{"first_run_completed":true}"#).expect("old cfg");
    assert!(old_cfg.auto_check_updates);
    assert_eq!(old_cfg.last_update_check_unix_ms, 0);

    assert!(!is_check_due(false, 0, 10_000_000_000));
    assert!(is_check_due(true, 0, 10_000_000_000));

    let (tag, ver) =
        parse_release_tag_from_url("https://github.com/davuses/dictor-tinyasr-en/releases/tag/v0.3.0")
            .unwrap();
    assert_eq!(tag, "v0.3.0");
    assert_eq!(
        ver,
        SemVer {
            major: 0,
            minor: 3,
            patch: 0
        }
    );
    assert!(parse_semver("v0.3.0-beta.1").is_none());

    let sums = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  dictor.exe\n";
    assert_eq!(
        parse_sha256sums(sums, "dictor.exe").as_deref(),
        Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
    );
    assert!(parse_sha256sums(sums, "missing.exe").is_none());

    let target: ReleaseTarget = build_release_target(tag, ver);
    let st_avail = UpdateStatus::Available(target.clone());
    assert!(st_avail.has_tray_badge());
    assert_eq!(
        st_avail.tray_menu_label().as_deref(),
        Some("Update to v0.3.0")
    );

    let st_dl = UpdateStatus::Downloading {
        version: "0.3.0".into(),
        received_bytes: 50,
        total_bytes: Some(100),
    };
    assert_eq!(st_dl.download_percent(), Some(50));
    assert_eq!(
        st_dl.tray_menu_label().as_deref(),
        Some("Downloading update v0.3.0 (50%)…")
    );

    assert_eq!(
        parse_cli_mode(&["dictor".into()]).unwrap(),
        UpdateCliMode::Normal
    );
    assert!(parse_cli_mode(&["dictor".into(), "--apply-update".into()]).is_err());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn linux_install_kind_and_target_version_asset_names() {
    let target = SemVer {
        major: 0,
        minor: 4,
        patch: 1,
    };
    assert_eq!(
        detect_linux_install_kind(None, Path::new("/usr/bin/dictor")),
        InstallKind::Deb
    );
    assert_eq!(
        detect_linux_install_kind(None, Path::new("/home/user/bin/dictor")),
        InstallKind::Portable
    );
    assert_eq!(
        detect_linux_install_kind(
            Some(std::ffi::OsStr::new("/tmp/.mount_Dictor/AppRun")),
            Path::new("/tmp/.mount_Dictor/usr/bin/dictor")
        ),
        InstallKind::Portable
    );

    assert_eq!(
        asset_name_for_linux_install(target, InstallKind::Deb),
        "dictor_0.4.1_amd64.deb"
    );
    assert_eq!(
        asset_name_for_linux_install(target, InstallKind::AppImage),
        "Dictor-linux-x86_64.AppImage"
    );
    assert_eq!(
        asset_name_for_linux_install(target, InstallKind::Portable),
        "Dictor-linux-x86_64.tar.gz"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn linux_appimage_requires_bundle_and_real_type2_header() {
    let root = unique_temp_dir("image_kind");
    let image = root.join("Мой Диктор");
    let kind = |exe: &str| detect_linux_install_kind(Some(image.as_os_str()), Path::new(exe));
    let mounted = "/tmp/.mount_Dictor/usr/bin/dictor";
    fs::write(&image, b"not an image").unwrap();
    assert_eq!(kind(mounted), InstallKind::Portable);
    fs::write(&image, b"\x7fELF\x02\x01\x01\x00AI\x02").unwrap();
    assert_eq!(kind(mounted), InstallKind::AppImage);
    assert_eq!(kind("/usr/bin/dictor"), InstallKind::Deb);
    assert_eq!(kind("/home/user/dictor"), InstallKind::Portable);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn sha256sums_rejects_duplicates_and_respects_24h_interval() {
    let h1 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let h2 = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
    let dup = format!("{h1}  Dictor-linux-x86_64.tar.gz\n{h2}  Dictor-linux-x86_64.tar.gz\n");
    assert!(parse_sha256sums(&dup, "Dictor-linux-x86_64.tar.gz").is_none());

    let now = 500_000_000_000_u64;
    assert!(!is_check_due(false, 0, now));
    assert!(!is_check_due(true, now - CHECK_INTERVAL_MS + 1, now));
    assert!(is_check_due(true, now - CHECK_INTERVAL_MS, now));
}

#[cfg(target_os = "linux")]
#[test]
fn tar_gz_extractor_accepts_regular_dictor_and_rejects_symlinks() {
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use tar::{Builder, EntryType, Header};
    use tinyasr_desktop::update::apply::linux_imp::extract_dictor_from_tar_gz;

    let dir = unique_temp_dir("linux_tar");

    let good_tar = dir.join("good.tar.gz");
    {
        let f = fs::File::create(&good_tar).unwrap();
        let enc = GzEncoder::new(f, Compression::default());
        let mut builder = Builder::new(enc);
        let payload = b"#!/bin/sh\necho ok\n";
        let mut header = Header::new_gnu();
        header.set_size(payload.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "Dictor-linux-x86_64/dictor", &payload[..])
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    let out_bin = dir.join("dictor-out");
    extract_dictor_from_tar_gz(&good_tar, &out_bin).unwrap();
    assert_eq!(fs::read(&out_bin).unwrap(), b"#!/bin/sh\necho ok\n");

    assert!(extract_dictor_from_tar_gz(&good_tar, &out_bin).is_err());
    assert_eq!(fs::read(&out_bin).unwrap(), b"#!/bin/sh\necho ok\n");

    let bad_sym = dir.join("sym.tar.gz");
    {
        let f = fs::File::create(&bad_sym).unwrap();
        let enc = GzEncoder::new(f, Compression::default());
        let mut builder = Builder::new(enc);
        let mut header = Header::new_gnu();
        header.set_entry_type(EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        header.set_link_name("/etc/passwd").unwrap();
        header.set_path("dictor").unwrap();
        header.set_cksum();
        builder.append(&header, std::io::empty()).unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    assert!(extract_dictor_from_tar_gz(&bad_sym, &dir.join("sym-out")).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "требует сетевого доступа к github.com"]
fn live_github_winhttp_check_and_checksums_smoke() {
    use std::sync::atomic::AtomicBool;
    use tinyasr_desktop::update::{REPO_URL, build_release_target, current_asset_name, transport};

    let (tag, ver) =
        transport::resolve_latest_tag(&format!("{REPO_URL}/releases/latest")).expect("resolve tag");
    let target = build_release_target(tag, ver);
    let cancel = AtomicBool::new(false);
    let sums = transport::download_text(&target.checksums_url, &cancel).expect("download sums");
    assert!(
        parse_sha256sums(&sums, current_asset_name()).is_some(),
        "SHA256SUMS.txt must contain current asset"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn linux_rejects_untrusted_cleanup_and_rolls_back_before_gtk_ready() {
    use std::os::unix::fs::DirBuilderExt;
    use std::process::{Command, Stdio};

    let dir = unique_temp_dir("gtk_rollback");
    let stage = dir.join("dictor-update-test");
    fs::DirBuilder::new().mode(0o700).create(&stage).unwrap();
    let target = dir.join("custom-dictor");
    let staged = stage.join("dictor");
    fs::write(&target, b"previous").unwrap();
    fs::copy(env!("CARGO_BIN_EXE_dictor"), &staged).unwrap();
    let command = || {
        let mut cmd = Command::new(&staged);
        for key in [
            "HOME",
            "TMPDIR",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
            "XDG_RUNTIME_DIR",
        ] {
            cmd.env(key, &dir);
        }
        cmd.env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("APPIMAGE")
            .env("GDK_BACKEND", "x11")
            .stderr(Stdio::null());
        cmd
    };
    let status = command()
        .args(["--cleanup-update", "--helper-pid", "0", "--bak"])
        .arg(&target)
        .arg("--staging")
        .arg(&stage)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(2));
    assert!(staged.exists() && target.exists());
    let status = command()
        .args(["--apply-update", "--pid", "0", "--target"])
        .arg(&target)
        .arg("--staged")
        .arg(&staged)
        .arg("--staging")
        .arg(&stage)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1));
    assert!(
        fs::read_dir(&stage)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("pending-"))
    );
    assert_eq!(fs::read(&target).unwrap(), b"previous");
    assert!(!dir.join("custom-dictor.bak").exists());
    fs::remove_dir_all(dir).unwrap();
}


#[test]
fn reject_upstream_release() {
    assert!(parse_release_tag_from_url("https://github.com/sefga/dictor-tinyasr/releases/tag/v9.0.0").is_none());
}
