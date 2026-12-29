#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_os = "linux"))]
use tinyasr_desktop::app::coordinator::run_application;
#[cfg(not(target_os = "linux"))]
use tinyasr_desktop::app::single_instance::{InstanceCheck, acquire_or_notify_existing};
use tinyasr_desktop::asr::engine::AsrEngine;
use tinyasr_desktop::update::apply::{run_apply_update_mode, run_cleanup_update_mode};
use tinyasr_desktop::update::{UpdateCliMode, parse_cli_mode};

#[cfg(target_os = "windows")]
fn show_error_box(msg: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows::core::PCWSTR;

    let title: Vec<u16> = "Диктор — Ошибка"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let body: Vec<u16> = msg.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(body.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(target_os = "macos")]
fn show_error_box(msg: &str) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAlert, NSAlertStyle};
    use objc2_foundation::NSString;

    eprintln!("Диктор — Ошибка: {msg}");
    if let Some(mtm) = MainThreadMarker::new() {
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Critical);
        alert.setMessageText(&NSString::from_str("Диктор — Ошибка"));
        alert.setInformativeText(&NSString::from_str(msg));
        alert.runModal();
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn show_error_box(msg: &str) {
    eprintln!("Диктор — Ошибка: {msg}");
}

fn main() {
    #[cfg(target_os = "linux")]
    // SAFETY: no other threads have been started yet.
    unsafe {
        tinyasr_desktop::ui::linux::overlay::prepare_layer_shell()
    };
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let args: Vec<String> = std::env::args().collect();
    match parse_cli_mode(&args) {
        Ok(UpdateCliMode::ApplyUpdate(apply_args)) => {
            std::process::exit(run_apply_update_mode(&apply_args));
        }
        Ok(UpdateCliMode::CleanupUpdate(cleanup_args)) => {
            run_cleanup_update_mode(&cleanup_args);
        }
        Ok(UpdateCliMode::Normal) => {}
        Err(error) => {
            show_error_box(&error);
            std::process::exit(2);
        }
    }

    #[cfg(target_os = "linux")]
    {
        use tinyasr_desktop::app::single_instance::{
            IpcCommand, IpcReply, LinuxInstanceResult, acquire_or_send_command,
        };
        use tinyasr_desktop::ui::linux::run_linux_application;

        let user_args: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();

        // Служебный режим cleanup-update мог передать значения флагов; не трактуем их как пользовательские команды.
        let is_cleanup = args.iter().any(|a| a == "--cleanup-update");
        let (cmd, spawn_if_absent) = if is_cleanup || user_args.is_empty() {
            (IpcCommand::Settings, true)
        } else if user_args.len() > 1 {
            eprintln!(
                "Ошибка: допустим только один ключ (--toggle, --start, --stop, --cancel, --settings)."
            );
            std::process::exit(2);
        } else {
            match user_args[0] {
                "--settings" => (IpcCommand::Settings, true),
                "--start" => (IpcCommand::Start, true),
                "--toggle" => (IpcCommand::Toggle, true),
                "--stop" => (IpcCommand::Stop, false),
                "--cancel" => (IpcCommand::Cancel, false),
                other => {
                    eprintln!(
                        "Неизвестный ключ: {other}. Допустимо: --toggle, --start, --stop, --cancel, --settings."
                    );
                    std::process::exit(2);
                }
            }
        };

        let instance_guard = match acquire_or_send_command(cmd, spawn_if_absent) {
            Ok(LinuxInstanceResult::Primary(guard)) => guard,
            Ok(LinuxInstanceResult::NoPrimary) => std::process::exit(0),
            Ok(LinuxInstanceResult::Replied(IpcReply::Ok)) => std::process::exit(0),
            Ok(LinuxInstanceResult::Replied(IpcReply::Busy)) => {
                eprintln!("busy");
                std::process::exit(1);
            }
            Ok(LinuxInstanceResult::Replied(IpcReply::Denied)) => {
                eprintln!("denied");
                std::process::exit(1);
            }
            Ok(LinuxInstanceResult::Replied(IpcReply::Invalid)) => {
                eprintln!("invalid");
                std::process::exit(1);
            }
            Err(error) => {
                show_error_box(&error);
                std::process::exit(1);
            }
        };

        let engine = match AsrEngine::load_embedded() {
            Ok(e) => e,
            Err(err) => {
                show_error_box(&err);
                std::process::exit(1);
            }
        };

        let initial_cmd = if !is_cleanup && !user_args.is_empty() {
            Some(cmd)
        } else {
            None
        };
        if let Err(err) = run_linux_application(engine, &instance_guard, initial_cmd) {
            show_error_box(&err);
            std::process::exit(1);
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        let instance_guard = match acquire_or_notify_existing() {
            Ok(InstanceCheck::Primary(guard)) => guard,
            Ok(InstanceCheck::AlreadyRunning) => return,
            Err(error) => {
                show_error_box(&error);
                return;
            }
        };

        let engine = match AsrEngine::load_embedded() {
            Ok(e) => e,
            Err(err) => {
                show_error_box(&err);
                return;
            }
        };

        if let Err(err) = run_application(engine, &instance_guard) {
            show_error_box(&err);
        }
    }
}
