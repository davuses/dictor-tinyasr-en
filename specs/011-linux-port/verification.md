# Протокол проверки: Диктор для Linux 0.4.0

Дата: 2026-12-30
Среда сборки и автотестов:
- Linux: WSL2 Ubuntu 24.04.3 LTS (`x86_64`, `rustc 1.101.0`, `libgtk-4-dev 4.14.5`, `libasound2-dev`, `glibc 2.39`, `CARGO_TARGET_DIR=/root/dictor-linux-target`).
- Windows: Windows (`rustc 1.97.1`, `x86_64-pc-windows-msvc`).

## Решение: публикация заблокирована

Проверено 34 из 36 задач. Открыты T030 (целевая сборка и приёмка) и T036 (паритет вставки на Wayland). Текущие локальные пакеты требуют **glibc 2.39**, а не 2.35. Их нельзя прикладывать к релизу 0.4.0. На Wayland `current_target()` не подтверждает фокус нативного приложения. Диктор оставляет итог для ручной вставки, а не отправляет клавиши неизвестному получателю. Разрешение `uaccess` само по себе этого не меняет. Проверка только наличия `DISPLAY` или `/dev/uinput` не является решением.

## Повторная проверка после исправлений

| Проверка | Результат | Наблюдение |
|---|---|---|
| `cargo check --all-targets --locked` | **PASS** | WSL Ubuntu 24.04, x86_64; успешно. |
| `cargo clippy --no-deps --all-targets --locked -- -D warnings` | **PASS** | Без предупреждений в приложении; существующий dead_code в vendor/tinyasr не входит в --no-deps. |
| `cargo test --release --locked` | **PASS** | Linux: 62 unit + 3 asr_smoke + 4 linux_port + 9 update_smoke = 78 passed, 5 ignored, 0 failed. В том числе отказ запуска до GTK и откат. |
| `cargo build --release --locked` | **PASS** | Release x86-64, stripped. |
| `cargo test --release --locked --lib clipboard::paste::imp::tests::x11_private_selection_roundtrip -- --ignored --exact` | **PASS** | WSLg: 1 passed, отдельный X11 selection, 5 MIME, включая 512 КиБ, восстановление, защита после смены владельца. |
| `file / readelf -h -V / ldd $CARGO_TARGET_DIR/release/dictor` | **PASS** | x86-64, все зависимости найдены, максимальная версия GLIBC_2.39. |
| `bash scripts/build-linux.sh --skip-build` | **FAIL** | Этот бинарник требует GLIBC_2.39, предел GLIBC_2.35. Блокировка публикации ожидаема и корректна. |
| `bash scripts/build-linux.sh --skip-build --allow-newer-glibc --optional-appimage` | **PASS** | Только локальные tar.gz, deb и временный AppDir, без AppImage; не для публикации. |
| `tar -tzf; dpkg-deb -I/-c/-x/-e; cmp; sha256sum -c SHA256SUMS.txt` | **PASS** | 2/2: совпали суммы, ELF, документация и лицензии, setup-input.sh, 70-dictor.rules и maintainer scripts. |
| `dbus-run-session -- cargo test --release --locked --test linux_port gtk_settings_and_ipc_smoke -- --ignored --exact` | **PASS** | WSLg: оба распакованных пакета × X11 и Wayland, 4/4. GTK, языки импорта, IPC, права профиля. Для X11 есть предупреждение EGL DRI3, рендер Cairo. |
| `dictor CLI: --stop / --cancel / --unknown / --toggle --cancel / --staging / --bak` | **PASS** | Коды 0, 0, 2, 2, 2, 2. |
| `dbus-run-session: GlobalShortcuts test double` | **PASS** | Подтверждены CreateSession, ранний Response и BindShortcuts; не проверяет физическое нажатие. |
| `dbus-run-session: dictor --apply-update (private TMPDIR)` | **PASS** | Успешное обновление переносимой копии с пробелом в имени, сигнал готовности GTK, удаление staging и .bak, повторное подключение IPC. |
| `bash -n / sh -n; isolated setup-input.sh and embedded helper` | **PASS** | Оба варианта: повторная установка, удаление, защита чужих файлов и ссылок, purge в тестовых путях. Настоящие права ОС не менялись. |
| `CI & Release: YAML, bash -n, isolated release gates` | **PASS** | Linux steps совпадают. Не приняты незакрытая T030, новая открытая задача, неверная версия. Принят тестовый полный список. Публикация не запускалась. |
| `Windows: cargo check --all-targets --locked; cargo clippy --no-deps --all-targets --locked -- -D warnings; cargo test --release --locked` | **PASS** | 60 unit + 3 asr_smoke + 1 linux_port + 6 update_smoke = 70 passed, 4 ignored, 0 failed. |
| `cargo test --manifest-path android/rust/Cargo.toml --locked --offline` | **PASS** | Windows-host: 166 passed, 0 failed, временный target удалён. |
| `Android apksig ApkVerifier (local APKs)` | **PASS** | Два существующих APK, подписи v2 и v3 проверены, сертификаты совпадают между собой. Не новая сборка и не сравнение с опубликованным релизом. |

## Контрольные суммы локального прогона (не релиз)

```text
8eeadb97e5855be87ed4894b0b9a7cd5fa3502dd9304e71f28103492bc6aee81  dictor
d9419f0769fe30f1e5f2a52fe4ccae9ae44dde8ffe06d381c00a698d32ab62aa  Dictor-linux-x86_64.tar.gz
e0dcc579dc8f6814096c62586a623f04dd9251f5b5414bd4325dbca4943be9a8  dictor_0.4.0_amd64.deb
```

## Что НЕ проверено в этой среде (NOT VERIFIED)

- **Базовая сборка `glibc 2.35` на `ubuntu-22.04` и сборка финального `.AppImage` через `appimagetool`** — **NOT VERIFIED** (предусмотрена в GitHub Actions CI `linux` job; в WSL Ubuntu 24.04 стоит `glibc 2.39` и отсутствует `appimagetool`).
- **SC-01 (живая диктовка X11 / Wayland, 10 фраз + 5 отмен, фокус, `Ctrl + Super`, лимит 15 мин)** — **NOT VERIFIED** (требуется реальный ПК Ubuntu/Debian GNOME Wayland, KDE Plasma, Sway/Hyprland; WSL не заменяет живую матрицу).
- **SC-02 (живая проверка 5 MIME-форматов буфера обмена, смена владельца, терминалы, `uinput` / `XTest`)** — **NOT VERIFIED** (логика планировщика и автомата владения покрыта unit-тестами).
- **SC-03 (трей без AppIndicator, темы Светлая/Тёмная, масштабирование 100/150/200%, живые `pkexec`/udev ACL и отзыв, смена сессии)** — **NOT VERIFIED** (протокол IPC, экранирование `.desktop` и выбор fallback-режимов покрыты тестами).
- **SC-04 (параллельная живая диктовка + импорт MP3/Opus/M4A/FLAC/OGG/MP4/WebM/MKV, обрыв микрофона, восстановление WAV/draft)** — **NOT VERIFIED** в живом UI (`tests/asr_smoke.rs` подтвердил параллельность на синтетическом потоке и отмену/ошибку файла).
- **SC-05 (живое обновление по HTTPS, откат `.bak` на реальном запущенном AppImage/tar.gz, чистая установка/удаление `.deb`)** — **NOT VERIFIED** (валидация SHA-256, дубликатов, `.tar.gz`-экстрактора, `InstallKind` и `.bak`-отката покрыта `tests/update_smoke.rs`).
- **SC-06 (контроль нулевых сетевых вызовов за 24 ч, аудит лога на живой речи, прогон macOS CI и Android тестов/подписи APK)** — **NOT VERIFIED** (локальные проверки Android описаны выше; macOS, сверка с прошлым сертификатом и живая проверка приватности ещё нужны).
- Примечание по `libgtk4-layer-shell0`: в штатных репозиториях Ubuntu 22.04/24.04 пакет отсутствует (подтверждено `apt-cache policy`), поэтому реализована опциональная динамическая загрузка `libgtk4-layer-shell.so.0` через `dlopen` с переходом на неактивирующее X11/XWayland-окно (Cairo + `x11rb`) и системные уведомления.
