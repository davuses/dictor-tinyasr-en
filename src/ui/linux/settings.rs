use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Mutex;

use crossbeam_channel::{Sender, unbounded};
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;

use super::copy_from_window;
use crate::audio::capture::{AudioInputDeviceInfo, list_input_devices};
use crate::hotkey::binding::{HotkeyBinding, ModifierKey, TriggerMode, VK_ESCAPE, is_modifier_vk};
use crate::hotkey::linux::{
    HotkeyCapabilities, LinuxKeyboardHook, manual_input_setup_instructions, run_uaccess_helper,
};
use crate::storage::config::{LanguageMode, UserConfig};
use crate::ui::linux::WakeHandle;
use crate::ui::theme::{
    SettingsLayoutMetrics, hotkey_keycaps, language_segment_label, smooth_level,
    trigger_mode_segment_label,
};
use crate::update::{InstallKind, UpdateStatus, current_linux_install_kind};

pub static HOTKEY_CAPTURE_RX: Mutex<Option<crossbeam_channel::Receiver<(u32, bool)>>> =
    Mutex::new(None);

#[derive(Clone, Debug)]
pub enum SettingsAction {
    ConfigUpdated(UserConfig),
    ToggleMicTest(bool),
    MinimizedToTray,
    ExitRequested,
    OpenImport,
    DroppedAudio(Result<PathBuf, String>),
    CheckUpdates,
    InstallUpdate,
    OpenReleaseNotes,
    ManualToggle,
    ManualCancel,
    ManualPause,
    ManualCopyLast,
    OpenRecordings,
    RecoverRecording,
}

struct SettingsInner {
    config: UserConfig,
    devices: Vec<AudioInputDeviceInfo>,
    mic_testing: bool,
    mic_level_smooth: f32,
    capturing_hotkey: bool,
    capture_held_mods: BTreeSet<ModifierKey>,
    capture_peak_mods: BTreeSet<ModifierKey>,
    capture_any_key_down: bool,
    update_status: UpdateStatus,
    action_tx: Sender<SettingsAction>,
    wake: WakeHandle,

    window: gtk4::Window,
    banner_box: gtk4::Box,
    lbl_banner: gtk4::Label,
    lbl_backend_status: gtk4::Label,
    btn_uaccess_enable: gtk4::Button,
    btn_uaccess_remove: gtk4::Button,
    keycaps_box: gtk4::Box,
    btn_hotkey: gtk4::Button,
    mode_buttons: [gtk4::ToggleButton; 3],
    lang_buttons: [gtk4::ToggleButton; 3],
    spin_hold: gtk4::SpinButton,
    combo_mic: gtk4::DropDown,
    bar_mic: gtk4::ProgressBar,
    btn_mic_test: gtk4::Button,
    sw_live: gtk4::Switch,
    sw_sound: gtk4::Switch,
    sw_history: gtk4::Switch,
    sw_autostart: gtk4::Switch,
    sw_auto_updates: gtk4::Switch,
    btn_toggle_rec: gtk4::Button,
    btn_pause: gtk4::Button,
    history: gtk4::Box,
    last_result_box: gtk4::Box,
    lbl_last_result: gtk4::Label,
    lbl_update_status: gtk4::Label,
    bar_update: gtk4::ProgressBar,
    btn_update: gtk4::Button,
}

pub struct SettingsWindow {
    inner: Rc<RefCell<SettingsInner>>,
}

fn emit_action(st: &SettingsInner, action: SettingsAction) {
    let _ = st.action_tx.send(action);
    st.wake.post();
}

fn format_linux_keycaps(binding: &HotkeyBinding) -> Vec<String> {
    hotkey_keycaps(binding)
        .into_iter()
        .map(|cap| match cap.as_str() {
            "Win" => "Super".to_string(),
            "LWin" => "LSuper".to_string(),
            "RWin" => "RSuper".to_string(),
            other => other.to_string(),
        })
        .collect()
}

fn rebuild_keycaps(box_w: &gtk4::Box, binding: &HotkeyBinding) {
    while let Some(child) = box_w.first_child() {
        box_w.remove(&child);
    }
    let caps = format_linux_keycaps(binding);
    for (idx, cap) in caps.iter().enumerate() {
        if idx > 0 {
            let plus = gtk4::Label::new(Some("+"));
            plus.add_css_class("dictor-muted");
            box_w.append(&plus);
        }
        let lbl = gtk4::Label::new(Some(cap));
        lbl.add_css_class("dictor-keycap");
        box_w.append(&lbl);
    }
}

fn make_card(spacing: i32) -> gtk4::Box {
    let b = gtk4::Box::new(gtk4::Orientation::Vertical, spacing);
    b.add_css_class("dictor-card");
    b
}

fn make_switch_row(label: &str) -> (gtk4::Box, gtk4::Switch) {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    let lbl = gtk4::Label::new(Some(label));
    lbl.set_halign(gtk4::Align::Start);
    lbl.set_hexpand(true);
    lbl.set_wrap(true);
    let sw = gtk4::Switch::new();
    sw.set_valign(gtk4::Align::Center);
    row.append(&lbl);
    row.append(&sw);
    (row, sw)
}

fn update_backend_ui(st: &SettingsInner, caps: &HotkeyCapabilities) {
    st.lbl_backend_status.set_text(&format!(
        "Перехват: {} — {}",
        caps.backend.label_ru(),
        caps.status_summary
    ));
    st.btn_hotkey.set_sensitive(caps.supports_hold);
    for button in &st.mode_buttons {
        button.set_sensitive(caps.supports_hold);
    }
    st.spin_hold.set_sensitive(caps.supports_hold);
    let show_uaccess = caps.session_is_wayland;
    st.btn_uaccess_enable
        .set_visible(show_uaccess && !(caps.has_evdev_access && caps.has_uinput_access));
    st.btn_uaccess_remove.set_visible(show_uaccess);
}

fn sync_config_to_widgets(st: &mut SettingsInner, cfg: &UserConfig) {
    st.config = cfg.clone();
    rebuild_keycaps(&st.keycaps_box, &cfg.hotkey);

    for (idx, mode) in TriggerMode::all().iter().enumerate() {
        st.mode_buttons[idx].set_active(*mode == cfg.trigger_mode);
    }
    for (idx, lang) in LanguageMode::all().iter().enumerate() {
        st.lang_buttons[idx].set_active(*lang == cfg.language_mode);
    }
    st.spin_hold.set_value(cfg.hold_threshold_ms as f64);

    st.sw_live.set_active(cfg.show_live_text);
    st.sw_sound.set_active(cfg.sound_cues);
    st.sw_history.set_active(cfg.persist_history);
    st.sw_autostart.set_active(cfg.autostart);
    st.sw_auto_updates.set_active(cfg.auto_check_updates);

    st.devices = list_input_devices();
    let mut names = vec!["Системный микрофон (по умолчанию)".to_string()];
    let mut selected = 0_u32;
    for (idx, dev) in st.devices.iter().enumerate() {
        names.push(dev.name.clone());
        if cfg.input_device_id.as_deref() == Some(dev.id.as_str()) {
            selected = (idx + 1) as u32;
        }
    }
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let model = gtk4::StringList::new(&refs);
    st.combo_mic.set_model(Some(&model));
    st.combo_mic.set_selected(selected);

    update_backend_ui(st, &LinuxKeyboardHook::capabilities());
}

impl SettingsWindow {
    pub fn create(
        config: UserConfig,
        actions: Sender<SettingsAction>,
        wake: WakeHandle,
    ) -> Result<Self, String> {
        let window = gtk4::Window::new();
        window.set_title(Some("Диктор — Настройки"));
        window.set_default_size(
            SettingsLayoutMetrics::WIDTH as i32,
            SettingsLayoutMetrics::HEIGHT as i32,
        );
        window.set_resizable(true);
        window.add_css_class("dictor-window");

        let scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .build();
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        root.set_margin_top(14);
        root.set_margin_bottom(14);
        root.set_margin_start(16);
        root.set_margin_end(16);

        let title = gtk4::Label::new(Some("Диктор"));
        title.add_css_class("dictor-title");
        title.set_halign(gtk4::Align::Start);
        let subtitle = gtk4::Label::new(Some(
            "Офлайн-диктовка (tinyasr Zipformer2 + Silero VAD) — без отправки аудио в сеть",
        ));
        subtitle.add_css_class("dictor-muted");
        subtitle.set_halign(gtk4::Align::Start);
        subtitle.set_wrap(true);
        root.append(&title);
        root.append(&subtitle);

        let banner_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        banner_box.add_css_class("dictor-banner");
        let lbl_banner = gtk4::Label::new(None);
        lbl_banner.set_halign(gtk4::Align::Start);
        lbl_banner.set_wrap(true);
        banner_box.append(&lbl_banner);
        banner_box.set_visible(false);
        root.append(&banner_box);

        // Карточка горячей клавиши и режимов.
        let card_hk = make_card(8);
        let hk_hdr = gtk4::Label::new(Some("Горячая клавиша и режим"));
        hk_hdr.add_css_class("dictor-section");
        hk_hdr.set_halign(gtk4::Align::Start);
        card_hk.append(&hk_hdr);

        let hk_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let keycaps_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        keycaps_box.set_hexpand(true);
        let btn_hotkey = gtk4::Button::with_label("Назначить");
        hk_row.append(&keycaps_box);
        hk_row.append(&btn_hotkey);
        card_hk.append(&hk_row);

        let mode_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let mode_buttons = [
            gtk4::ToggleButton::with_label(trigger_mode_segment_label(TriggerMode::Hybrid)),
            gtk4::ToggleButton::with_label(trigger_mode_segment_label(TriggerMode::PushToTalk)),
            gtk4::ToggleButton::with_label(trigger_mode_segment_label(TriggerMode::Toggle)),
        ];
        for btn in &mode_buttons {
            btn.add_css_class("dictor-seg");
            btn.set_hexpand(true);
            mode_row.append(btn);
        }
        mode_buttons[1].set_group(Some(&mode_buttons[0]));
        mode_buttons[2].set_group(Some(&mode_buttons[0]));
        card_hk.append(&mode_row);

        let hold_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let hold_lbl = gtk4::Label::new(Some("Порог удержания (мс):"));
        hold_lbl.set_hexpand(true);
        hold_lbl.set_halign(gtk4::Align::Start);
        let adj = gtk4::Adjustment::new(
            config.hold_threshold_ms as f64,
            150.0,
            1000.0,
            25.0,
            100.0,
            0.0,
        );
        let spin_hold = gtk4::SpinButton::new(Some(&adj), 1.0, 0);
        hold_row.append(&hold_lbl);
        hold_row.append(&spin_hold);
        card_hk.append(&hold_row);

        let lang_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let lang_buttons = [
            gtk4::ToggleButton::with_label(language_segment_label(LanguageMode::Auto)),
            gtk4::ToggleButton::with_label(language_segment_label(LanguageMode::Ru)),
            gtk4::ToggleButton::with_label(language_segment_label(LanguageMode::En)),
        ];
        for btn in &lang_buttons {
            btn.add_css_class("dictor-seg");
            btn.set_hexpand(true);
            lang_row.append(btn);
        }
        lang_buttons[1].set_group(Some(&lang_buttons[0]));
        lang_buttons[2].set_group(Some(&lang_buttons[0]));
        card_hk.append(&lang_row);
        root.append(&card_hk);

        // Карточка прав Linux (evdev/uinput, портал, CLI).
        let card_perm = make_card(6);
        let perm_hdr = gtk4::Label::new(Some("Интеграция ввода Linux"));
        perm_hdr.add_css_class("dictor-section");
        perm_hdr.set_halign(gtk4::Align::Start);
        let lbl_backend_status = gtk4::Label::new(None);
        lbl_backend_status.set_halign(gtk4::Align::Start);
        lbl_backend_status.set_wrap(true);
        lbl_backend_status.add_css_class("dictor-muted");
        let perm_btns = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let btn_uaccess_enable = gtk4::Button::with_label("Включить доступ (uaccess)");
        btn_uaccess_enable.add_css_class("dictor-accent");
        let btn_uaccess_remove = gtk4::Button::with_label("Отозвать доступ");
        btn_uaccess_remove.add_css_class("dictor-danger");
        let btn_copy_instr = gtk4::Button::with_label("Копировать команды");
        perm_btns.append(&btn_uaccess_enable);
        perm_btns.append(&btn_uaccess_remove);
        perm_btns.append(&btn_copy_instr);

        let expander = gtk4::Expander::new(Some("Команды терминала и системные привязки"));
        let instr_lbl = gtk4::Label::new(Some(manual_input_setup_instructions()));
        instr_lbl.set_halign(gtk4::Align::Start);
        instr_lbl.set_wrap(true);
        instr_lbl.set_selectable(true);
        instr_lbl.add_css_class("dictor-muted");
        expander.set_child(Some(&instr_lbl));

        card_perm.append(&perm_hdr);
        card_perm.append(&lbl_backend_status);
        let warning = gtk4::Label::new(Some(
            "uaccess разрешает всем процессам активного пользователя читать нажатия клавиш и имитировать ввод, не только Диктору.",
        ));
        warning.set_wrap(true);
        warning.set_visible(crate::hotkey::linux::is_session_wayland());
        card_perm.append(&warning);
        card_perm.append(&perm_btns);
        card_perm.append(&expander);
        root.append(&card_perm);

        // Карточка микрофона.
        let card_mic = make_card(8);
        let mic_hdr = gtk4::Label::new(Some("Микрофон"));
        mic_hdr.add_css_class("dictor-section");
        mic_hdr.set_halign(gtk4::Align::Start);
        let combo_mic = gtk4::DropDown::new(None::<gtk4::StringList>, None::<gtk4::Expression>);
        combo_mic.set_hexpand(true);
        let test_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let bar_mic = gtk4::ProgressBar::new();
        bar_mic.set_hexpand(true);
        bar_mic.set_valign(gtk4::Align::Center);
        let btn_mic_test = gtk4::Button::with_label("Проверить");
        test_row.append(&bar_mic);
        test_row.append(&btn_mic_test);
        card_mic.append(&mic_hdr);
        card_mic.append(&combo_mic);
        card_mic.append(&test_row);
        root.append(&card_mic);

        // Переключатели поведения.
        let card_opts = make_card(8);
        let opts_hdr = gtk4::Label::new(Some("Поведение и данные"));
        opts_hdr.add_css_class("dictor-section");
        opts_hdr.set_halign(gtk4::Align::Start);
        card_opts.append(&opts_hdr);
        let (r_live, sw_live) = make_switch_row("Показывать живой текст на панели");
        let (r_sound, sw_sound) = make_switch_row("Звуковые сигналы начала и конца");
        let (r_hist, sw_history) = make_switch_row("Сохранять историю последних 10 фраз");
        let (r_auto, sw_autostart) = make_switch_row("Запускать вместе с системой");
        let (r_upd, sw_auto_updates) =
            make_switch_row("Автоматически проверять обновления (раз в 24 ч)");
        for row in [r_live, r_sound, r_hist, r_auto, r_upd] {
            card_opts.append(&row);
        }
        root.append(&card_opts);

        // Последний результат (доступен вручную даже при выключенной истории, FR-06).
        let last_result_box = make_card(6);
        let last_hdr = gtk4::Label::new(Some("Последний результат диктовки"));
        last_hdr.add_css_class("dictor-section");
        last_hdr.set_halign(gtk4::Align::Start);
        let lbl_last_result = gtk4::Label::new(None);
        lbl_last_result.set_halign(gtk4::Align::Start);
        lbl_last_result.set_wrap(true);
        lbl_last_result.add_css_class("dictor-muted");
        let btn_copy_last = gtk4::Button::with_label("Копировать последнюю фразу");
        btn_copy_last.add_css_class("dictor-accent");
        last_result_box.append(&last_hdr);
        last_result_box.append(&lbl_last_result);
        last_result_box.append(&btn_copy_last);
        last_result_box.set_visible(false);
        root.append(&last_result_box);
        let history = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        let history_expander =
            gtk4::Expander::new(Some("История — нажмите фразу, чтобы скопировать"));
        history_expander.set_child(Some(&history));
        root.append(&history_expander);

        // Карточка обновлений.
        let card_upd = make_card(8);
        let upd_hdr = gtk4::Label::new(Some("Обновление"));
        upd_hdr.add_css_class("dictor-section");
        upd_hdr.set_halign(gtk4::Align::Start);
        let lbl_update_status = gtk4::Label::new(None);
        lbl_update_status.set_halign(gtk4::Align::Start);
        lbl_update_status.set_wrap(true);
        let bar_update = gtk4::ProgressBar::new();
        bar_update.set_visible(false);
        let upd_btns = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let btn_check_upd = gtk4::Button::with_label("Проверить");
        let btn_update =
            gtk4::Button::with_label(if current_linux_install_kind() == InstallKind::Deb {
                "Скачать .deb"
            } else {
                "Обновить"
            });
        btn_update.add_css_class("dictor-accent");
        btn_update.set_visible(false);
        let btn_release_notes = gtk4::Button::with_label("Страница релиза");
        upd_btns.append(&btn_check_upd);
        upd_btns.append(&btn_update);
        upd_btns.append(&btn_release_notes);
        card_upd.append(&upd_hdr);
        card_upd.append(&lbl_update_status);
        card_upd.append(&bar_update);
        card_upd.append(&upd_btns);
        root.append(&card_upd);

        // Дублирование действий трея (FR-09) — работает даже без StatusNotifierWatcher.
        let card_actions = make_card(8);
        let act_hdr = gtk4::Label::new(Some("Управление и инструменты"));
        act_hdr.add_css_class("dictor-section");
        act_hdr.set_halign(gtk4::Align::Start);
        let row1 = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let btn_toggle_rec = gtk4::Button::with_label("Старт / Стоп");
        btn_toggle_rec.add_css_class("dictor-accent");
        let btn_cancel_rec = gtk4::Button::with_label("Отмена");
        let btn_pause = gtk4::Button::with_label("Пауза");
        row1.append(&btn_toggle_rec);
        row1.append(&btn_cancel_rec);
        row1.append(&btn_pause);

        let row2 = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let btn_import = gtk4::Button::with_label("Распознать аудио…");
        let btn_recordings = gtk4::Button::with_label("Папка записей");
        let btn_recover = gtk4::Button::with_label("Восстановить запись");
        row2.append(&btn_import);
        row2.append(&btn_recordings);
        row2.append(&btn_recover);

        let row3 = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let btn_hide = gtk4::Button::with_label("Свернуть в трей");
        btn_hide.set_hexpand(true);
        let btn_exit = gtk4::Button::with_label("Выход");
        btn_exit.add_css_class("dictor-danger");
        row3.append(&btn_hide);
        row3.append(&btn_exit);

        card_actions.append(&act_hdr);
        card_actions.append(&row1);
        card_actions.append(&row2);
        card_actions.append(&row3);
        root.append(&card_actions);

        scroll.set_child(Some(&root));
        window.set_child(Some(&scroll));

        let inner = Rc::new(RefCell::new(SettingsInner {
            config: config.clone(),
            devices: Vec::new(),
            mic_testing: false,
            mic_level_smooth: 0.0,
            capturing_hotkey: false,
            capture_held_mods: BTreeSet::new(),
            capture_peak_mods: BTreeSet::new(),
            capture_any_key_down: false,
            update_status: UpdateStatus::Idle,
            action_tx: actions,
            wake,
            window: window.clone(),
            banner_box,
            lbl_banner,
            lbl_backend_status,
            btn_uaccess_enable: btn_uaccess_enable.clone(),
            btn_uaccess_remove: btn_uaccess_remove.clone(),
            keycaps_box,
            btn_hotkey: btn_hotkey.clone(),
            mode_buttons: mode_buttons.clone(),
            lang_buttons: lang_buttons.clone(),
            spin_hold: spin_hold.clone(),
            combo_mic: combo_mic.clone(),
            bar_mic,
            btn_mic_test: btn_mic_test.clone(),
            sw_live: sw_live.clone(),
            sw_sound: sw_sound.clone(),
            sw_history: sw_history.clone(),
            sw_autostart: sw_autostart.clone(),
            sw_auto_updates: sw_auto_updates.clone(),
            btn_toggle_rec: btn_toggle_rec.clone(),
            btn_pause: btn_pause.clone(),
            history,
            last_result_box,
            lbl_last_result,
            lbl_update_status,
            bar_update,
            btn_update: btn_update.clone(),
        }));

        // Закрытие окна сворачивает в трей, не завершая процесс.
        let inner_close = inner.clone();
        window.connect_close_request(move |_| {
            let st = inner_close.borrow();
            emit_action(&st, SettingsAction::MinimizedToTray);
            glib::Propagation::Stop
        });

        // Перетаскивание одного аудиофайла прямо на окно Настроек.
        let drop = gtk4::DropTarget::new(gio::File::static_type(), gtk4::gdk::DragAction::COPY);
        let inner_drop = inner.clone();
        drop.connect_drop(move |_, value, _, _| {
            if let Ok(file) = value.get::<gio::File>()
                && let Some(path) = file.path()
            {
                let st = inner_drop.borrow();
                emit_action(&st, SettingsAction::DroppedAudio(Ok(path)));
                return true;
            }
            false
        });
        window.add_controller(drop);

        // Захват горячей клавиши.
        let inner_hk = inner.clone();
        btn_hotkey.connect_clicked(move |_| {
            let mut st = inner_hk.borrow_mut();
            if st.capturing_hotkey {
                st.capturing_hotkey = false;
                st.btn_hotkey.set_label("Назначить");
                LinuxKeyboardHook::set_capture_channel(None);
                if let Ok(mut slot) = HOTKEY_CAPTURE_RX.lock() {
                    *slot = None;
                }
            } else {
                let (tx, rx) = unbounded();
                st.capturing_hotkey = true;
                st.capture_held_mods.clear();
                st.capture_peak_mods.clear();
                st.capture_any_key_down = false;
                st.btn_hotkey.set_label("Нажмите клавиши…");
                if let Ok(mut slot) = HOTKEY_CAPTURE_RX.lock() {
                    *slot = Some(rx);
                }
                LinuxKeyboardHook::set_capture_channel(Some(tx));
            }
        });

        // Режимы и языки.
        for (idx, mode) in TriggerMode::all().into_iter().enumerate() {
            let inner_m = inner.clone();
            mode_buttons[idx].connect_toggled(move |btn| {
                if !btn.is_active() {
                    return;
                }
                let Ok(mut st) = inner_m.try_borrow_mut() else {
                    return;
                };
                st.config.trigger_mode = mode;
                emit_action(&st, SettingsAction::ConfigUpdated(st.config.clone()));
            });
        }
        for (idx, lang) in LanguageMode::all().into_iter().enumerate() {
            let inner_l = inner.clone();
            lang_buttons[idx].connect_toggled(move |btn| {
                if !btn.is_active() {
                    return;
                }
                let Ok(mut st) = inner_l.try_borrow_mut() else {
                    return;
                };
                st.config.language_mode = lang;
                emit_action(&st, SettingsAction::ConfigUpdated(st.config.clone()));
            });
        }

        let inner_hold = inner.clone();
        spin_hold.connect_value_changed(move |spin| {
            let Ok(mut st) = inner_hold.try_borrow_mut() else {
                return;
            };
            st.config.hold_threshold_ms = (spin.value().round() as u32).clamp(150, 1000);
            emit_action(&st, SettingsAction::ConfigUpdated(st.config.clone()));
        });

        let inner_mic = inner.clone();
        combo_mic.connect_selected_notify(move |dd| {
            let Ok(mut st) = inner_mic.try_borrow_mut() else {
                return;
            };
            let sel = dd.selected() as usize;
            st.config.input_device_id = if sel == 0 {
                None
            } else {
                st.devices.get(sel - 1).map(|d| d.id.clone())
            };
            emit_action(&st, SettingsAction::ConfigUpdated(st.config.clone()));
        });

        let inner_test = inner.clone();
        btn_mic_test.connect_clicked(move |_| {
            let mut st = inner_test.borrow_mut();
            st.mic_testing = !st.mic_testing;
            st.btn_mic_test.set_label(if st.mic_testing {
                "Стоп"
            } else {
                "Проверить"
            });
            if !st.mic_testing {
                st.mic_level_smooth = 0.0;
                st.bar_mic.set_fraction(0.0);
            }
            emit_action(&st, SettingsAction::ToggleMicTest(st.mic_testing));
        });

        macro_rules! wire_switch {
            ($sw:expr, $field:ident) => {{
                let inner_sw = inner.clone();
                $sw.connect_active_notify(move |sw| {
                    let Ok(mut st) = inner_sw.try_borrow_mut() else {
                        return;
                    };
                    st.config.$field = sw.is_active();
                    emit_action(&st, SettingsAction::ConfigUpdated(st.config.clone()));
                });
            }};
        }
        wire_switch!(sw_live, show_live_text);
        wire_switch!(sw_sound, sound_cues);
        wire_switch!(sw_history, persist_history);
        wire_switch!(sw_autostart, autostart);
        wire_switch!(sw_auto_updates, auto_check_updates);

        // Кнопки uaccess (pkexec) и копирования команд.
        for (button, install) in [(btn_uaccess_enable, true), (btn_uaccess_remove, false)] {
            let state = inner.clone();
            button.connect_clicked(move |_| {
                let state = state.clone();
                {
                    let st = state.borrow();
                    st.btn_uaccess_enable.set_sensitive(false);
                    st.btn_uaccess_remove.set_sensitive(false);
                }
                glib::MainContext::default().spawn_local(async move {
                    let msg = match gio::spawn_blocking(move || run_uaccess_helper(install)).await {
                        Ok(Ok(msg) | Err(msg)) => msg,
                        Err(_) => "Помощник настройки завершился с ошибкой.".into(),
                    };
                    let st = state.borrow();
                    st.btn_uaccess_enable.set_sensitive(true);
                    st.btn_uaccess_remove.set_sensitive(true);
                    update_backend_ui(&st, &LinuxKeyboardHook::capabilities());
                    st.lbl_banner.set_text(&msg);
                    st.banner_box.set_visible(true);
                });
            });
        }
        let inner_ci = inner.clone();
        btn_copy_instr.connect_clicked(move |_| {
            let st = inner_ci.borrow();
            let res = copy_from_window(manual_input_setup_instructions());
            st.lbl_banner.set_text(if res.is_ok() {
                "Команды настройки скопированы в буфер обмена."
            } else {
                "Не удалось скопировать — раскройте блок ниже и выделите команды вручную."
            });
            st.banner_box.set_visible(true);
        });

        let inner_cl = inner.clone();
        btn_copy_last.connect_clicked(move |_| {
            emit_action(&inner_cl.borrow(), SettingsAction::ManualCopyLast);
        });
        let inner_cu = inner.clone();
        btn_check_upd.connect_clicked(move |_| {
            emit_action(&inner_cu.borrow(), SettingsAction::CheckUpdates);
        });
        let inner_iu = inner.clone();
        btn_update.connect_clicked(move |_| {
            emit_action(&inner_iu.borrow(), SettingsAction::InstallUpdate);
        });
        let inner_rn = inner.clone();
        btn_release_notes.connect_clicked(move |_| {
            emit_action(&inner_rn.borrow(), SettingsAction::OpenReleaseNotes);
        });
        let inner_tr = inner.clone();
        btn_toggle_rec.connect_clicked(move |_| {
            emit_action(&inner_tr.borrow(), SettingsAction::ManualToggle);
        });
        let inner_cr = inner.clone();
        btn_cancel_rec.connect_clicked(move |_| {
            emit_action(&inner_cr.borrow(), SettingsAction::ManualCancel);
        });
        let inner_p = inner.clone();
        btn_pause.connect_clicked(move |_| {
            emit_action(&inner_p.borrow(), SettingsAction::ManualPause);
        });
        let inner_imp = inner.clone();
        btn_import.connect_clicked(move |_| {
            emit_action(&inner_imp.borrow(), SettingsAction::OpenImport);
        });
        let inner_rec = inner.clone();
        btn_recordings.connect_clicked(move |_| {
            emit_action(&inner_rec.borrow(), SettingsAction::OpenRecordings);
        });
        let inner_rcv = inner.clone();
        btn_recover.connect_clicked(move |_| {
            emit_action(&inner_rcv.borrow(), SettingsAction::RecoverRecording);
        });
        let inner_hide = inner.clone();
        btn_hide.connect_clicked(move |_| {
            emit_action(&inner_hide.borrow(), SettingsAction::MinimizedToTray);
        });
        let inner_exit = inner.clone();
        btn_exit.connect_clicked(move |_| {
            emit_action(&inner_exit.borrow(), SettingsAction::ExitRequested);
        });

        {
            let mut st = inner.borrow_mut();
            sync_config_to_widgets(&mut st, &config);
        }

        Ok(Self { inner })
    }

    pub fn show(&self, config: &UserConfig) {
        let mut st = self.inner.borrow_mut();
        sync_config_to_widgets(&mut st, config);
        st.window.present();
    }

    pub fn hide(&self) {
        let mut st = self.inner.borrow_mut();
        if st.capturing_hotkey {
            st.capturing_hotkey = false;
            st.btn_hotkey.set_label("Назначить");
            LinuxKeyboardHook::set_capture_channel(None);
            if let Ok(mut slot) = HOTKEY_CAPTURE_RX.lock() {
                *slot = None;
            }
        }
        st.window.set_visible(false);
    }

    pub fn set_recording_state(&self, recording: bool, paused: bool) {
        let st = self.inner.borrow();
        st.btn_toggle_rec.set_label(if recording {
            "Идёт запись — Стоп"
        } else {
            "Старт"
        });
        st.btn_toggle_rec.set_sensitive(!paused);
        st.btn_pause.set_label(if paused {
            "Возобновить"
        } else {
            "Пауза"
        });
    }

    pub fn set_history(&self, items: &[crate::storage::history::HistoryItem]) {
        let st = self.inner.borrow();
        while let Some(child) = st.history.first_child() {
            st.history.remove(&child);
        }
        for item in items {
            let text = item.text.clone();
            let preview: String = text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(48)
                .collect();
            let button = gtk4::Button::with_label(&preview);
            button.connect_clicked(move |b| b.clipboard().set_text(&text));
            st.history.append(&button);
        }
    }

    pub fn is_visible(&self) -> bool {
        self.inner.borrow().window.is_visible()
    }

    pub fn set_banner(&self, text: Option<&str>) {
        let st = self.inner.borrow();
        if let Some(msg) = text {
            st.lbl_banner.set_text(msg);
            st.banner_box.set_visible(true);
        } else {
            st.banner_box.set_visible(false);
        }
    }

    pub fn set_last_result_notice(&self, status: Option<&str>) {
        let st = self.inner.borrow();
        if let Some(msg) = status {
            st.lbl_last_result.set_text(msg);
            st.last_result_box.set_visible(true);
        } else {
            st.last_result_box.set_visible(false);
        }
    }

    pub fn refresh_capabilities_ui(&self) {
        let st = self.inner.borrow();
        update_backend_ui(&st, &LinuxKeyboardHook::capabilities());
    }

    pub fn set_mic_level(&self, level: f32) {
        let mut st = self.inner.borrow_mut();
        st.mic_level_smooth = smooth_level(st.mic_level_smooth, level);
        st.bar_mic.set_fraction(st.mic_level_smooth as f64);
    }

    pub fn set_mic_test_stopped(&self) {
        let mut st = self.inner.borrow_mut();
        st.mic_testing = false;
        st.mic_level_smooth = 0.0;
        st.bar_mic.set_fraction(0.0);
        st.btn_mic_test.set_label("Проверить");
    }

    pub fn set_update_status(&self, status: &UpdateStatus) {
        let mut st = self.inner.borrow_mut();
        st.update_status = status.clone();
        st.lbl_update_status
            .set_text(&status.settings_status_text());
        if let Some(pct) = status.download_percent() {
            st.bar_update.set_visible(true);
            st.bar_update.set_fraction(pct as f64 / 100.0);
        } else {
            st.bar_update.set_visible(false);
        }
        st.btn_update
            .set_visible(matches!(status, UpdateStatus::Available(_)));
    }

    pub fn poll_hotkey_capture(
        &self,
        rx_slot: &mut Option<crossbeam_channel::Receiver<(u32, bool)>>,
    ) {
        let Some(rx) = rx_slot.as_ref() else {
            return;
        };
        let mut done = false;
        let mut captured_binding: Option<HotkeyBinding> = None;

        {
            let mut st = self.inner.borrow_mut();
            while let Ok((vk, is_down)) = rx.try_recv() {
                if is_down && vk == VK_ESCAPE {
                    done = true;
                    break;
                }
                if let Some(mod_key) = ModifierKey::from_vk(vk) {
                    if is_down {
                        st.capture_held_mods.insert(mod_key);
                        st.capture_peak_mods.insert(mod_key);
                    } else {
                        st.capture_held_mods.remove(&mod_key);
                        if st.capture_held_mods.is_empty()
                            && !st.capture_any_key_down
                            && !st.capture_peak_mods.is_empty()
                        {
                            let candidate = HotkeyBinding {
                                modifiers: st.capture_peak_mods.iter().copied().collect(),
                                key: None,
                            }
                            .normalized();
                            if candidate.is_valid() {
                                captured_binding = Some(candidate);
                            }
                            done = true;
                            break;
                        }
                    }
                } else if is_down && !is_modifier_vk(vk) {
                    st.capture_any_key_down = true;
                    let candidate = HotkeyBinding {
                        modifiers: st.capture_held_mods.iter().copied().collect(),
                        key: Some(vk),
                    }
                    .normalized();
                    if candidate.is_valid() {
                        captured_binding = Some(candidate);
                    }
                    done = true;
                    break;
                }
            }
            if done {
                st.capturing_hotkey = false;
                st.btn_hotkey.set_label("Назначить");
                if let Some(binding) = captured_binding {
                    st.config.hotkey = binding;
                    rebuild_keycaps(&st.keycaps_box, &st.config.hotkey);
                    emit_action(&st, SettingsAction::ConfigUpdated(st.config.clone()));
                }
            }
        }

        if done {
            LinuxKeyboardHook::set_capture_channel(None);
            *rx_slot = None;
        }
    }
}
