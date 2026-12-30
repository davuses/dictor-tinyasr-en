# История изменений (Changelog)

## [0.4.0] - 2026-12-29

### Добавлено
- **Порт Dictor для Linux (`x86_64-unknown-linux-gnu`, `glibc 2.35+`, X11 и Wayland, [spec.md](specs/011-linux-port/spec.md)):**
  - Нативный **GTK4** интерфейс (`src/ui/linux/`) с палитрой `ThemePalette`, живым переключением светлой/тёмной темы через `org.freedesktop.portal.Settings` / GTK4, масштабированием с прокруткой, клавиатурной навигацией, окнами Настроек (включая все 5 переключателей и дублирование действий трея) и Импорта аудио с drag-and-drop и экспортом UTF-8 `.txt` без перезаписи.
  - Гибридная плавающая мини-панель (`src/ui/linux/overlay.rs`): динамическая загрузка `libgtk4-layer-shell.so.0` для KDE/wlroots, неактивирующее `override_redirect` X11/XWayland-окно с Cairo-рендером для X11 и GNOME Wayland (без расширений), и системные уведомления без текста речи как крайний fallback.
  - Системный трей через `StatusNotifierItem` (`ksni`/D-Bus) с историей последних 10 фраз, проверкой `StatusNotifierWatcher` и автоматическим показом Настроек с подсказкой при отсутствии хоста трея.
  - Гибридный перехват глобальной клавиши (`Ctrl + Super` по умолчанию, `src/hotkey/linux.rs`): `XInput2` на X11, `evdev` с фильтром клавиатур и закрытием дескрипторов при блокировке/сне (`systemd-logind`) на Wayland, fallback на `org.freedesktop.portal.GlobalShortcuts` и честный режим CLI без ложной поддержки удержания/Esc.
  - Защищённый single-instance IPC поверх Unix-сокета в `$XDG_RUNTIME_DIR` (с fallback при превышении `SUN_LEN`, правами `0700`/`0600` и проверкой `SO_PEERCRED`) и CLI-команды `--toggle`, `--start`, `--stop`, `--cancel`, `--settings`.
  - Многоуровневая доставка текста (`src/clipboard/paste/linux.rs`): `ext-data-control-v1`/`zwlr-data-control-manager-v1` (Wayland) и X11/XWayland `CLIPBOARD` selection, сохранение и восстановление переносимых MIME при сохранении владения, определение терминалов, вставка через `XTest` при проверенной цели X11, ручная вставка на Wayland и честное разделение статусов с ручным копированием последней фразы (включая выключенную историю).
  - Воспроизведение звуковых сигналов `START_WAV`/`STOP_WAV` через output-поток `cpal` (`src/audio/chime.rs`), снижение приоритета только потока импорта на Linux (`src/asr/worker.rs`) и XDG-автозапуск `~/.config/autostart/dictor.desktop` с корректным экранированием и поддержкой `$APPIMAGE` (`src/storage/autostart.rs`).
  - Встроенное HTTPS-обновление на чистом Rust (`ureq` + `rustls` + `webpki-roots` + `sha2`, `src/update/`) с проверкой официальных хостов GitHub, запретом дубликатов SHA-256 и ссылок при распаковке `.tar.gz`, атомарной заменой с `.bak`-откатом для `.tar.gz` и `AppImage`, и ссылкой на `.deb` без подмены `/usr/bin/dictor`.
  - Упаковка `packaging/linux/`, `scripts/build-linux.sh` (`Dictor-linux-x86_64.tar.gz`, `dictor_0.4.0_amd64.deb`, `Dictor-linux-x86_64.AppImage`, правило `70-dictor.rules` с `TAG+="uaccess"`, помощник `setup-input.sh`), Linux-джобы в `.github/workflows/ci.yml` и `release.yml`, тесты `tests/linux_port.rs` и `tests/update_smoke.rs`.
  - Утверждена поправка конституции `1.3.0 → 1.4.0` с добавлением платформы Linux.

### Исправлено
- **Падение на macOS 13 / 14 / 15.0–15.3 при вставке после диктовки ([Issue #3](https://github.com/sefga/dictor-tinyasr/issues/3), `src/clipboard/paste.rs`):** добавлена runtime-проверка `respondsToSelector(sel!(accessBehavior))` перед вызовом `NSPasteboard.accessBehavior` (появился только в macOS 15.4). Спасибо **@antonstu** за отчёт о падении и анализ первопричины.
- **Проверка наличия артефакта текущей ОС при поиске обновлений ([Issue #3](https://github.com/sefga/dictor-tinyasr/issues/3), `src/update/mod.rs`):** добавлен `filter_release_with_platform_asset(...)` и unit-тест — теперь обновление на Windows/macOS/Linux предлагается только если `SHA256SUMS.txt` целевого релиза содержит бинарник для текущей платформы.

## [0.3.2] - 2026-12-21

### Исправлено
- **Надёжная автовставка на Windows ([spec.md](specs/010-fix-windows-paste/spec.md), `src/clipboard/paste.rs`, `src/app/coordinator.rs`):**
  - Исключён вывод сырых системных ошибок Win32 (включая `Операция успешно завершена. (0x00000000)`) в оверлей: техническая диагностика (`operation`, `format`, `code`) пишется в `app.log`, пользователю показываются понятные сообщения.
  - Введена строгая проверка переносимых форматов буфера обмена (без копирования небезопасных OLE/GDI-хендлов).
  - Добавлен резервный Unicode-ввод (`KEYEVENTF_UNICODE`), если буфер обмена не удаётся безопасно сохранить или подготовить.
  - Снимок `GetClipboardSequenceNumber()` и проверка владельца буфера выполняются после `CloseClipboard()`; исходы отправки и восстановления разделены, чтобы сбой восстановления не скрывал результат вставки.
  - Добавлена безопасная обработка частично принятого `SendInput` без повторной отправки текста.
  - Добавлены 7 регрессионных тестов (`src/clipboard/paste/imp/tests.rs`) и обновлён `dist/dictor.exe` под версию `0.3.2`.

## [0.3.1] - 2026-12-11

### Добавлено и улучшено
- **Полный визуальный паритет интерфейса macOS с Windows (`src/ui/macos/`, [spec.md](specs/008-macos-ui-parity/spec.md)):**
  - Заменены стандартные кнопки и селекторы AppKit на кастомные векторные компоненты (`DictorButtonView`, `DictorSelectorView` + нативное меню `NSMenu`, `DictorBadgeView`, `DictorTextBoxBgView`, `DictorDropZoneView`) с единой мятно-изумрудной палитрой и пиктограммами из `src/ui/theme.rs`.
  - Добавлено живое переключение светлой и тёмной темы через `viewDidChangeEffectiveAppearance` и принудительный вывод окон Настроек и Импорта на передний план (`orderFrontRegardless` + `activate`).
- **Постоянная подпись `Dictor.app` в CI/релизах (`.github/workflows/ci.yml`, `release.yml`, `scripts/ci-macos-signing.sh`, `scripts/build-macos-app.sh`):**
  - Добавлен опциональный импорт сертификата `.p12` из секретов GitHub (`MACOS_CERT_P12`, `MACOS_CERT_PASSWORD`, `MACOS_SIGN_IDENTITY`) во временную связку ключей с безопасным откатом на `ad-hoc` при отсутствии секретов.
  - Автоматическая синхронизация `CFBundleShortVersionString` в `Info.plist` из `Cargo.toml` при сборке бандла и инструкция по настройке постоянной подписи в [README.md](README.md).

### Исправлено
- **Надёжное отображение капсулы диктовки поверх окон на Windows (`src/ui/windows/overlay.rs`, `src/app/coordinator.rs`):** при показе и периодически во время видимости восстанавливается z-order (`SetWindowPos` с `HWND_TOPMOST` и `SWP_NOACTIVATE`), чтобы браузеры (включая Chrome) не перекрывали капсулу без перехвата фокуса клавиатуры.
- Пересобран портативный Windows-бинарник `dist/dictor.exe` под версию `0.3.1`.

## [0.3.0] - 2026-12-08

### Добавлено
- **Обновление в один клик (Windows и macOS)** без установщика и без новых внешних Cargo-крейтов (`src/update/`, [spec.md](specs/006-one-click-updater/spec.md)):
  - Тихая read-only проверка последнего стабильного релиза `vX.Y.Z` через редирект GitHub Releases (при старте и раз в 24 часа, с тумблером отключения в Настройках и нулём фоновых запросов при отключении).
  - Индикатор и пункт быстрого обновления в трее Windows (`TrayController` + однократный `NIF_INFO`) и меню-баре macOS (`NSStatusItem`), а также блок версии, прогресса загрузки, кнопки «Обновить» и ссылки «Что нового» в Настройках.
  - Нативный транспорт (`WinHTTP` + `BCrypt` на Windows, `curl` + `shasum` + `ditto` на macOS) со строгой проверкой `SHA256SUMS.txt`.
  - Отложенный перезапуск до окончания активной диктовки или импорта аудио, замена на месте через self-trampoline (`--apply-update` / `--cleanup-update`) с сохранением пользовательского имени файла и `.bak`-откатом при сбое, fallback в UAC / «Загрузки» (Windows) и предложение установки в `/Applications` + сброс устаревшего Accessibility TCC на macOS.
- Динамические ссылки и бейдж последнего релиза в [README.md](README.md) (кнопки и версия всегда указывают на `releases/latest`).
- Пересобран портативный Windows-бинарник `dist/dictor.exe` под версию `0.3.0`.

## [0.2.0] - 2026-12-06

### Добавлено
- Нативный порт **Dictor** для **macOS (Apple Silicon / `aarch64-apple-darwin`)** на чистом Rust + AppKit (`objc2`), `CGEventTap`, `CoreAudio` (`cpal`) и `NSPasteboard` (PR #1 от `dumatel42`).
- Параллельное выполнение живой диктовки и офлайн-распознавания аудиофайлов на двух отдельных ASR-потоках (`tinyasr-dictation` и фоновый `tinyasr-import` поверх общей модели `Arc<Models>`) для **Windows** и **macOS**.
- Автоматическая сборка и публикация релизов для **Windows x64** (`dictor.exe`) и **macOS Apple Silicon** (`Dictor-macos-arm64.dmg`, `Dictor-macos-arm64.zip`) через GitHub Actions (`.github/workflows/ci.yml`, `.github/workflows/release.yml`) и опция `--package` в `scripts/build-macos-app.sh`.

### Исправлено
- Восстановлен строгий белый список переносимых форматов при снимке буфера обмена Windows (`src/clipboard/paste.rs`).
- Добавлена немедленная отправка ошибки `AsrUiEvent::FileFinished(Err(...))` и сброс `import_busy` при сбое отправки команды в поток импорта (`src/asr/worker.rs`).
- Расширен тест параллельности в `tests/asr_smoke.rs` для проверки обоих порядков запуска (диктовка во время импорта и импорт во время открытой диктовки).
- Пересобран и обновлён портативный Windows-бинарник `dist/dictor.exe` под версию `0.2.0`.

## [0.1.0] - 2026-12-03

### Добавлено
- Первый публичный релиз **Dictor** для Windows 10/11 x64 (`dictor.exe`, `tinyasr` Zipformer2 `en-ru-uk`, Silero VAD, WASAPI, оверлей Direct2D, восстановление черновиков и офлайн-импорт аудиофайлов).
