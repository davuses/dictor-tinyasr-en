use std::sync::{Arc, Mutex};

use crossbeam_channel::Sender;
use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem, SubMenu};

use crate::clipboard::paste::copy_text_to_clipboard;
use crate::storage::history::HistoryItem;
use crate::ui::icon::{IconState, render_status_rgba_with_badge};
use crate::ui::linux::WakeHandle;
use crate::update::UpdateStatus;

pub enum TrayAction {
    OpenSettings,
    TogglePause,
    CopyHistory(usize),
    OpenRecordings,
    RecoverRecording,
    ImportAudio,
    TriggerUpdate,
    Exit,
}

#[derive(Clone)]
struct TraySnapshot {
    icon_state: IconState,
    hotkey_label: String,
    paused: bool,
    history: Vec<HistoryItem>,
    update_status: UpdateStatus,
}

struct DictorTray {
    snapshot: Arc<Mutex<TraySnapshot>>,
    action_tx: Sender<TrayAction>,
    wake: WakeHandle,
}

fn truncate_preview(s: &str, max_chars: usize) -> String {
    let clean = s.replace(['\r', '\n'], " ");
    let mut chars = clean.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}...")
    } else {
        collected
    }
}

fn build_argb_icon(state: IconState, badge: bool) -> ksni::Icon {
    let rgba = render_status_rgba_with_badge(state, badge);
    // SNI IconPixmap ожидает ARGB32 в порядке байтов big-endian.
    let mut data = Vec::with_capacity(rgba.len());
    for chunk in rgba.as_chunks::<4>().0 {
        data.push(chunk[3]); // A
        data.push(chunk[0]); // R
        data.push(chunk[1]); // G
        data.push(chunk[2]); // B
    }
    ksni::Icon {
        width: 32,
        height: 32,
        data,
    }
}

impl ksni::Tray for DictorTray {
    fn id(&self) -> String {
        "com.tinyasr.dictor".into()
    }

    fn title(&self) -> String {
        "Диктор".into()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let snap = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        let state_label = match snap.icon_state {
            IconState::Idle => "Готов",
            IconState::Listening => "Запись…",
            IconState::Paused => "На паузе",
        };
        ksni::ToolTip {
            title: format!("Диктор — {state_label}"),
            description: format!("Горячая клавиша: {}", snap.hotkey_label),
            ..Default::default()
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let snap = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        vec![build_argb_icon(
            snap.icon_state,
            snap.update_status.has_tray_badge(),
        )]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.action_tx.send(TrayAction::OpenSettings);
        self.wake.post();
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let snap = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        let mut items: Vec<MenuItem<Self>> = Vec::new();

        if let Some(upd_label) = snap.update_status.tray_menu_label() {
            items.push(
                StandardItem {
                    label: upd_label,
                    activate: Box::new(|tray: &mut Self| {
                        let _ = tray.action_tx.send(TrayAction::TriggerUpdate);
                        tray.wake.post();
                    }),
                    ..Default::default()
                }
                .into(),
            );
            items.push(MenuItem::Separator);
        }

        items.push(
            StandardItem {
                label: "Настройки…".into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.action_tx.send(TrayAction::OpenSettings);
                    tray.wake.post();
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: "Распознать аудиофайл…".into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.action_tx.send(TrayAction::ImportAudio);
                    tray.wake.post();
                }),
                ..Default::default()
            }
            .into(),
        );

        let history_items: Vec<MenuItem<Self>> = if snap.history.is_empty() {
            vec![
                StandardItem {
                    label: "(пусто)".into(),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
            ]
        } else {
            snap.history
                .iter()
                .enumerate()
                .take(10)
                .map(|(idx, item)| {
                    let text_copy = item.text.clone();
                    StandardItem {
                        label: truncate_preview(&item.text, 44),
                        activate: Box::new(move |tray: &mut Self| {
                            let _ = copy_text_to_clipboard(&text_copy);
                            let _ = tray.action_tx.send(TrayAction::CopyHistory(idx));
                            tray.wake.post();
                        }),
                        ..Default::default()
                    }
                    .into()
                })
                .collect()
        };

        items.push(
            SubMenu {
                label: "Последние фразы (копировать)".into(),
                submenu: history_items,
                ..Default::default()
            }
            .into(),
        );

        items.push(
            StandardItem {
                label: "Открыть папку записей".into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.action_tx.send(TrayAction::OpenRecordings);
                    tray.wake.post();
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: "Распознать последнюю незавершённую запись".into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.action_tx.send(TrayAction::RecoverRecording);
                    tray.wake.post();
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            CheckmarkItem {
                label: "Пауза перехвата".into(),
                checked: snap.paused,
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.action_tx.send(TrayAction::TogglePause);
                    tray.wake.post();
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Выход".into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.action_tx.send(TrayAction::Exit);
                    tray.wake.post();
                }),
                ..Default::default()
            }
            .into(),
        );

        items
    }
}

/// Проверяет наличие `org.kde.StatusNotifierWatcher` на сессионной D-Bus шине.
pub fn probe_tray_host_available() -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else {
        return false;
    };
    zbus::blocking::Proxy::new(
        &conn,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    )
    .and_then(|p| p.get_property::<bool>("IsStatusNotifierHostRegistered"))
    .unwrap_or(false)
}

pub struct TrayController {
    snapshot: Arc<Mutex<TraySnapshot>>,
    handle: Option<ksni::blocking::Handle<DictorTray>>,
    host_available: bool,
}

impl TrayController {
    pub fn install(action_tx: Sender<TrayAction>, wake: WakeHandle) -> Result<Self, String> {
        let snapshot = Arc::new(Mutex::new(TraySnapshot {
            icon_state: IconState::Idle,
            hotkey_label: "Ctrl + Super".into(),
            paused: false,
            history: Vec::new(),
            update_status: UpdateStatus::Idle,
        }));
        let host_available = probe_tray_host_available();
        let tray = DictorTray {
            snapshot: snapshot.clone(),
            action_tx,
            wake,
        };
        let handle = tray.spawn().ok();
        Ok(Self {
            snapshot,
            host_available: handle.is_some() && host_available,
            handle,
        })
    }

    pub fn is_host_available(&self) -> bool {
        self.host_available
    }

    pub fn refresh_host_available(&mut self) -> bool {
        self.host_available = self.handle.is_some() && probe_tray_host_available();
        self.host_available
    }

    pub fn set_state(&mut self, state: IconState, hotkey_label: &str) {
        if let Ok(mut snap) = self.snapshot.lock() {
            snap.icon_state = state;
            snap.hotkey_label = hotkey_label.to_string();
            snap.paused = state == IconState::Paused;
        }
        if let Some(h) = &self.handle {
            let _ = h.update(|_| {});
        }
    }

    pub fn set_history(&mut self, items: &[HistoryItem]) {
        if let Ok(mut snap) = self.snapshot.lock() {
            snap.history = items.to_vec();
        }
        if let Some(h) = &self.handle {
            let _ = h.update(|_| {});
        }
    }

    pub fn set_update_status(&mut self, status: &UpdateStatus, hotkey_label: &str) {
        if let Ok(mut snap) = self.snapshot.lock() {
            snap.update_status = status.clone();
            snap.hotkey_label = hotkey_label.to_string();
        }
        if let Some(h) = &self.handle {
            let _ = h.update(|_| {});
        }
    }
}

impl Drop for TrayController {
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() {
            h.shutdown();
        }
    }
}
