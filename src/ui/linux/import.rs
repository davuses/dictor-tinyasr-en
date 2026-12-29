use std::cell::RefCell;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crossbeam_channel::Sender;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;

use super::copy_from_window;
use crate::storage::config::LanguageMode;
use crate::ui::linux::WakeHandle;
use crate::ui::theme::{ImportLayoutMetrics, language_segment_label};

const SUPPORTED_PATTERNS: &[&str] = &[
    "*.wav", "*.wave", "*.mp3", "*.m4a", "*.mp4", "*.aac", "*.adts", "*.opus", "*.ogg", "*.oga",
    "*.flac", "*.aif", "*.aiff", "*.aifc", "*.caf", "*.webm", "*.mkv",
];

pub enum ImportAction {
    Choose,
    Drop(Result<PathBuf, String>),
    Cancel,
    Copy,
    Save,
}

struct ImportInner {
    window: gtk4::Window,
    lang_buttons: [gtk4::ToggleButton; 3],
    selected_lang: LanguageMode,
    status_label: gtk4::Label,
    progress_bar: gtk4::ProgressBar,
    text_view: gtk4::TextView,
    drop_zone: gtk4::Box,
    choose_btn: gtk4::Button,
    cancel_btn: gtk4::Button,
    copy_btn: gtk4::Button,
    save_btn: gtk4::Button,
    text: String,
    busy: bool,
    tx: Sender<ImportAction>,
    wake: WakeHandle,
}

pub struct ImportWindow {
    inner: Rc<RefCell<ImportInner>>,
}

fn emit(st: &ImportInner, act: ImportAction) {
    let _ = st.tx.send(act);
    st.wake.post();
}

impl ImportWindow {
    pub fn create(actions: Sender<ImportAction>, wake: WakeHandle) -> Result<Self, String> {
        let window = gtk4::Window::new();
        window.set_title(Some("Диктор — Распознавание файла"));
        window.set_default_size(
            ImportLayoutMetrics::WIDTH as i32,
            ImportLayoutMetrics::HEIGHT as i32,
        );
        window.add_css_class("dictor-window");

        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        root.set_margin_top(14);
        root.set_margin_bottom(14);
        root.set_margin_start(16);
        root.set_margin_end(16);

        let top_card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        top_card.add_css_class("dictor-card");

        let drop_zone = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        drop_zone.add_css_class("dictor-drop");
        let drop_title = gtk4::Label::new(Some("Перетащите аудио- или видеофайл сюда"));
        drop_title.add_css_class("dictor-section");
        let drop_sub = gtk4::Label::new(Some(
            "MP3, Opus, M4A, WAV, FLAC, AAC, OGG, AIFF, CAF, MP4, WebM, MKV (только чтение)",
        ));
        drop_sub.add_css_class("dictor-muted");
        drop_sub.set_wrap(true);
        drop_zone.append(&drop_title);
        drop_zone.append(&drop_sub);
        top_card.append(&drop_zone);

        let ctrl_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let lang_buttons = [
            gtk4::ToggleButton::with_label(language_segment_label(LanguageMode::Auto)),
            gtk4::ToggleButton::with_label(language_segment_label(LanguageMode::Ru)),
            gtk4::ToggleButton::with_label(language_segment_label(LanguageMode::En)),
        ];
        for btn in &lang_buttons {
            btn.add_css_class("dictor-seg");
            ctrl_row.append(btn);
        }
        lang_buttons[0].set_active(true);
        lang_buttons[1].set_group(Some(&lang_buttons[0]));
        lang_buttons[2].set_group(Some(&lang_buttons[0]));

        let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        ctrl_row.append(&spacer);

        let choose_btn = gtk4::Button::with_label("Выбрать файл…");
        choose_btn.add_css_class("dictor-accent");
        let cancel_btn = gtk4::Button::with_label("Отмена");
        cancel_btn.set_sensitive(false);
        ctrl_row.append(&choose_btn);
        ctrl_row.append(&cancel_btn);
        top_card.append(&ctrl_row);

        let status_label = gtk4::Label::new(Some("Выберите файл для офлайн-распознавания."));
        status_label.set_halign(gtk4::Align::Start);
        status_label.set_wrap(true);
        status_label.add_css_class("dictor-muted");
        let progress_bar = gtk4::ProgressBar::new();
        top_card.append(&status_label);
        top_card.append(&progress_bar);
        root.append(&top_card);

        let bottom_card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        bottom_card.add_css_class("dictor-card");
        bottom_card.set_vexpand(true);

        let scroll = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .build();
        let text_view = gtk4::TextView::new();
        text_view.set_editable(false);
        text_view.set_wrap_mode(gtk4::WrapMode::WordChar);
        text_view.add_css_class("dictor-transcript");
        text_view.set_top_margin(8);
        text_view.set_bottom_margin(8);
        text_view.set_left_margin(10);
        text_view.set_right_margin(10);
        scroll.set_child(Some(&text_view));
        bottom_card.append(&scroll);

        let export_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let copy_btn = gtk4::Button::with_label("Копировать");
        copy_btn.set_sensitive(false);
        let save_btn = gtk4::Button::with_label("Сохранить в TXT…");
        save_btn.set_sensitive(false);
        let spacer2 = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        spacer2.set_hexpand(true);
        export_row.append(&spacer2);
        export_row.append(&copy_btn);
        export_row.append(&save_btn);
        bottom_card.append(&export_row);
        root.append(&bottom_card);

        window.set_child(Some(&root));

        let inner = Rc::new(RefCell::new(ImportInner {
            window: window.clone(),
            lang_buttons: lang_buttons.clone(),
            selected_lang: LanguageMode::Auto,
            status_label,
            progress_bar,
            text_view,
            drop_zone: drop_zone.clone(),
            choose_btn: choose_btn.clone(),
            cancel_btn: cancel_btn.clone(),
            copy_btn: copy_btn.clone(),
            save_btn: save_btn.clone(),
            text: String::new(),
            busy: false,
            tx: actions,
            wake,
        }));

        window.connect_close_request(|w| {
            w.set_visible(false);
            glib::Propagation::Stop
        });

        for (idx, lang) in LanguageMode::all().into_iter().enumerate() {
            let inner_l = inner.clone();
            lang_buttons[idx].connect_toggled(move |btn| {
                if btn.is_active() {
                    inner_l.borrow_mut().selected_lang = lang;
                }
            });
        }

        let inner_c = inner.clone();
        choose_btn.connect_clicked(move |_| emit(&inner_c.borrow(), ImportAction::Choose));
        let inner_x = inner.clone();
        cancel_btn.connect_clicked(move |_| emit(&inner_x.borrow(), ImportAction::Cancel));
        let inner_cp = inner.clone();
        copy_btn.connect_clicked(move |_| emit(&inner_cp.borrow(), ImportAction::Copy));
        let inner_sv = inner.clone();
        save_btn.connect_clicked(move |_| emit(&inner_sv.borrow(), ImportAction::Save));

        let drop = gtk4::DropTarget::new(gio::File::static_type(), gtk4::gdk::DragAction::COPY);
        let dz_enter = drop_zone.clone();
        drop.connect_enter(move |_, _, _| {
            dz_enter.add_css_class("dictor-drop-active");
            gtk4::gdk::DragAction::COPY
        });
        let dz_leave = drop_zone.clone();
        drop.connect_leave(move |_| {
            dz_leave.remove_css_class("dictor-drop-active");
        });
        let inner_d = inner.clone();
        drop.connect_drop(move |_, value, _, _| {
            inner_d
                .borrow()
                .drop_zone
                .remove_css_class("dictor-drop-active");
            if let Ok(file) = value.get::<gio::File>()
                && let Some(path) = file.path()
            {
                emit(&inner_d.borrow(), ImportAction::Drop(Ok(path)));
                return true;
            }
            emit(
                &inner_d.borrow(),
                ImportAction::Drop(Err("Не удалось прочитать перетащенный файл.".into())),
            );
            false
        });
        drop_zone.add_controller(drop);

        Ok(Self { inner })
    }

    pub fn show(&self, lang: LanguageMode) {
        let mut st = self.inner.borrow_mut();
        st.selected_lang = lang;
        let buttons = st.lang_buttons.clone();
        let window = st.window.clone();
        drop(st);
        for (idx, l) in LanguageMode::all().iter().enumerate() {
            buttons[idx].set_active(*l == lang);
        }
        window.present();
    }

    pub fn language(&self) -> LanguageMode {
        self.inner.borrow().selected_lang
    }

    pub fn is_visible(&self) -> bool {
        self.inner.borrow().window.is_visible()
    }

    pub fn set_busy(&self, busy: bool) {
        let mut st = self.inner.borrow_mut();
        st.busy = busy;
        st.choose_btn.set_sensitive(!busy);
        st.cancel_btn.set_sensitive(busy);
        if busy {
            st.copy_btn.set_sensitive(false);
            st.save_btn.set_sensitive(false);
        }
    }

    pub fn report(&self, message: &str) {
        self.inner.borrow().status_label.set_text(message);
    }

    pub fn progress(&self, percent: u32) {
        let frac = (percent.min(100) as f64) / 100.0;
        self.inner.borrow().progress_bar.set_fraction(frac);
    }

    pub fn finish(&self, result: Result<Option<String>, String>) {
        let mut st = self.inner.borrow_mut();
        st.busy = false;
        st.choose_btn.set_sensitive(true);
        st.cancel_btn.set_sensitive(false);
        match result {
            Ok(Some(text)) => {
                st.text_view.buffer().set_text(&text);
                let has_text = !text.trim().is_empty();
                st.copy_btn.set_sensitive(has_text);
                st.save_btn.set_sensitive(has_text);
                st.text = text;
                st.progress_bar.set_fraction(1.0);
                st.status_label.set_text("Готово.");
            }
            Ok(None) => {
                st.progress_bar.set_fraction(0.0);
                st.status_label.set_text("Распознавание отменено.");
            }
            Err(err) => {
                st.progress_bar.set_fraction(0.0);
                st.status_label.set_text(&format!("Ошибка: {err}"));
            }
        }
    }

    pub fn choose(&self) -> Result<Option<PathBuf>, String> {
        let parent = self.inner.borrow().window.clone();
        let dialog = gtk4::FileChooserNative::new(
            Some("Выберите аудио- или видеофайл"),
            Some(&parent),
            gtk4::FileChooserAction::Open,
            Some("Открыть"),
            Some("Отмена"),
        );
        let filter = gtk4::FileFilter::new();
        filter.set_name(Some("Аудио и видео (поддерживаемые)"));
        for pat in SUPPORTED_PATTERNS {
            filter.add_pattern(pat);
        }
        dialog.add_filter(&filter);

        let all_filter = gtk4::FileFilter::new();
        all_filter.set_name(Some("Все файлы"));
        all_filter.add_pattern("*");
        dialog.add_filter(&all_filter);

        let chosen = run_native_dialog_sync(&dialog);
        Ok(chosen)
    }

    pub fn copy(&self) -> Result<(), String> {
        let text = self.inner.borrow().text.clone();
        if text.trim().is_empty() {
            return Err("Нет текста для копирования.".into());
        }
        copy_from_window(&text)
    }

    pub fn save(&self) -> Result<bool, String> {
        let text = self.inner.borrow().text.clone();
        if text.trim().is_empty() {
            return Err("Нет текста для сохранения.".into());
        }
        let parent = self.inner.borrow().window.clone();
        let dialog = gtk4::FileChooserNative::new(
            Some("Сохранить расшифровку в UTF-8 TXT"),
            Some(&parent),
            gtk4::FileChooserAction::Save,
            Some("Сохранить"),
            Some("Отмена"),
        );
        dialog.set_current_name("transcript.txt");
        let Some(mut path) = run_native_dialog_sync(&dialog) else {
            return Ok(false);
        };
        if path.extension().is_none() {
            path.set_extension("txt");
        }
        write_new_utf8_txt(&path, &text)?;
        Ok(true)
    }
}

/// Записывает расшифровку без перезаписи существующего файла (`create_new(true)`).
pub fn write_new_utf8_txt(path: &Path, text: &str) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("Не удалось создать файл (возможно, он уже существует): {e}"))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("Ошибка записи файла: {e}"))
}

fn run_native_dialog_sync(dialog: &gtk4::FileChooserNative) -> Option<PathBuf> {
    let result = Rc::new(RefCell::new(None::<PathBuf>));
    let main_loop = glib::MainLoop::new(None, false);
    let res_cb = result.clone();
    let loop_cb = main_loop.clone();
    dialog.connect_response(move |d, resp| {
        if resp == gtk4::ResponseType::Accept
            && let Some(file) = d.file()
        {
            *res_cb.borrow_mut() = file.path();
        }
        d.hide();
        loop_cb.quit();
    });
    dialog.show();
    main_loop.run();
    result.borrow().clone()
}
