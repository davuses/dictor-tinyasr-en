<div align="center">

# Диктор (Dictor)

**Локальная офлайн-диктовка и расшифровка аудио на чистом Rust (`tinyasr`)**

<p>
  <a href="#нейросеть-и-стек"><img src="https://img.shields.io/badge/Made%20with-Rust-orange.svg" alt="Rust" /></a>
  <a href="#нейросеть-и-стек"><img src="https://img.shields.io/badge/Model-tinyasr%20(Zipformer2%20en--ru--uk)-blue.svg" alt="Engine: tinyasr" /></a>
  <a href="#нейросеть-и-стек"><img src="https://img.shields.io/badge/VAD-Silero%20VAD-green.svg" alt="VAD: Silero VAD" /></a>
  <a href="#скачать-и-запустить"><img src="https://img.shields.io/badge/Platform-Windows%20x64%20%7C%20macOS%20Apple%20Silicon%20%7C%20Linux%20x64-0078D6.svg" alt="Platform: Windows x64 | macOS | Linux x64" /></a>
  <a href="https://github.com/sefga/dictor-tinyasr/releases/latest"><img src="https://img.shields.io/github/v/release/sefga/dictor-tinyasr?label=Release&amp;color=2563EB" alt="Latest Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0--or--later-brightgreen.svg" alt="License: GPL-3.0-or-later" /></a>
</p>

<p>
  Превращает речь с микрофона в текст в любом окне (ChatGPT, Obsidian, Codex, Telegram, редакторы, терминалы) по горячей клавише и расшифровывает аудиофайлы <strong>полностью офлайн</strong> — без Python, Electron, FFmpeg, локальных серверов и видеокарты (<strong>0 ГБ VRAM</strong>).
</p>

<p>
  Внутри одного бинарного файла (~37 МиБ: портативный <a href="dist/dictor.exe"><code>dictor.exe</code></a> на Windows или нативный бандл <code>Dictor.app</code> на macOS) уже встроены веса нейросети <a href="https://github.com/dkaraush/tinyasr"><strong>tinyasr</strong></a> (<code>en-ru-uk</code>, Zipformer2) со встроенной пунктуацией и заглавными буквами, а также <strong>Silero VAD</strong>.
</p>

<p>
  <a href="https://github.com/sefga/dictor-tinyasr/releases/latest/download/dictor.exe"><img src="assets/badges/download-windows.svg" alt="Скачать для Windows — dictor.exe (x64)" height="68" /></a>
  &nbsp;&nbsp;
  <a href="https://github.com/sefga/dictor-tinyasr/releases/latest/download/Dictor-macos-arm64.dmg"><img src="assets/badges/download-macos.svg" alt="Скачать для Mac — Dictor-macos-arm64.dmg (Apple Silicon)" height="68" /></a>
  <br />
  <a href="https://github.com/sefga/dictor-tinyasr/releases/tag/android-v0.1.0-rc.3"><img src="https://img.shields.io/badge/Android-Тестовый_APK-3DDC84?style=for-the-badge&amp;logo=android&amp;logoColor=white" alt="Скачать тестовую версию для Android" height="40" /></a>
  &nbsp;&nbsp;
  <a href="https://github.com/sefga/dictor-tinyasr/releases/tag/linux-v0.4.0-rc.1"><img src="https://img.shields.io/badge/Linux-Тестовая_сборка-FCC624?style=for-the-badge&amp;logo=linux&amp;logoColor=111827" alt="Скачать тестовую сборку для Linux x86_64" height="40" /></a>
  <br />
  <sub>
    Актуальный релиз: <a href="https://github.com/sefga/dictor-tinyasr/releases/latest"><img src="https://img.shields.io/github/v/release/sefga/dictor-tinyasr?display_name=tag&amp;label=latest&amp;color=2563EB" alt="Последний релиз" valign="middle" /></a> ·
    Mac (ZIP-архив): <a href="https://github.com/sefga/dictor-tinyasr/releases/latest/download/Dictor-macos-arm64.zip"><code>Dictor-macos-arm64.zip</code></a> ·
    Windows из репозитория: <a href="dist/dictor.exe"><code>dist/dictor.exe</code></a> ·
    <a href="https://github.com/sefga/dictor-tinyasr/releases/latest/download/SHA256SUMS.txt"><code>SHA256SUMS.txt</code></a>
  </sub>
</p>

<p>
  <a href="#как-выглядит-диктор">Интерфейс</a> ·
  <a href="#возможности-и-защита-данных">Возможности</a> ·
  <a href="#скачать-и-запустить">Скачать и запустить</a> ·
  <a href="#нейросеть-и-стек">Стек</a> ·
  <a href="#оптимизация-под-слабое-железо-weak--low-end-cpu">Слабые ПК</a> ·
  <a href="#локальная-сборка-из-исходников">Сборка</a> ·
  <a href="#english-summary-for-search--global-users">English</a> ·
  <a href="#лицензирование-и-сторонние-компоненты">Лицензия</a>
</p>

</div>

> **Тестовые сборки:**
> - **Android** — предоставляется для тестирования ([`android-v0.1.0-rc.3`](https://github.com/sefga/dictor-tinyasr/releases/tag/android-v0.1.0-rc.3)). Выберите APK по архитектуре телефона в предварительном релизе; прямая запись с плавающей кнопки и другие возможности требуют проверки на устройстве. Инструкция по установке и сохранению данных доступна в [android/README.md](android/README.md).
> - **Linux x86_64** — предварительная сборка [`linux-v0.4.0-rc.1`](https://github.com/sefga/dictor-tinyasr/releases/tag/linux-v0.4.0-rc.1) включает `.deb` и `.tar.gz` (требуется `glibc 2.39+` — Ubuntu 24.04+ / свежие Fedora и Arch; на Wayland вставка выполняется через буфер + ручной `Ctrl+V`). Сборка не проходила живую проверку на реальном Linux-ПК — об ошибках сообщайте в Issues.

---

## Как выглядит Диктор

> **Примечание:** снимки ниже сделаны на **Windows в версии `v0.3.2`**. На macOS (AppKit) и Linux (GTK4) используются нативные окна системы.

<table align="center">
  <thead>
    <tr>
      <th align="center">Настройки и диктовка</th>
      <th align="center">Распознавание аудиофайлов</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td align="center" valign="top">
        <a href="assets/dictor-settings.png"><img src="assets/dictor-settings.png" width="300" alt="Окно настроек Диктора на Windows v0.3.2: горячая клавиша Ctrl + Win, режим Гибрид/Удержание/Переключение, язык Авто/RU/EN, выбор микрофона с проверкой сигнала, переключатели живого текста, звуковых сигналов, автозапуска и обновлений" /></a>
        <br /><br />
        <sub>
          <b>Единое окно настроек:</b> горячая клавиша (<code>Ctrl + Win</code>), режим (<code>Гибрид</code> / <code>Удержание</code> / <code>Переключение</code>), язык (<code>Авто</code> / <code>RU</code> / <code>EN</code>), выбор микрофона с проверкой сигнала, живой текст, звуковой сигнал, автозапуск и обновления.
        </sub>
      </td>
      <td align="center" valign="top">
        <a href="assets/dictor-file.png"><img src="assets/dictor-file.png" width="458" alt="Окно распознавания аудиофайлов Диктора на Windows v0.3.2: зона перетаскивания файла WAV, MP3, M4A, OGG, FLAC, OPUS, WEBM, кнопка выбора файла, переключатель языка Авто/RU/EN, полоса прогресса, поле результата и кнопки Копировать и Сохранить TXT" /></a>
        <br /><br />
        <sub>
          <b>Офлайн-расшифровка файлов:</b> перетащите файл или нажмите <code>Выбрать файл...</code>, задайте язык (<code>Авто</code> / <code>RU</code> / <code>EN</code>), следите за прогрессом и отменой. Результат можно скопировать или сохранить в UTF-8 <code>.txt</code>.
        </sub>
      </td>
    </tr>
    <tr>
      <th colspan="2" align="center">Меню в системном трее</th>
    </tr>
    <tr>
      <td colspan="2" align="center" valign="top">
        <a href="assets/dictor-tray.png"><img src="assets/dictor-tray.png" width="358" alt="Контекстное меню Диктора в системном трее Windows v0.3.2: Настройки, Распознать аудиофайл, Последние фразы (копировать), Открыть папку записей, Распознать последнюю незавершённую запись, Пауза перехвата, Выход" /></a>
        <br /><br />
        <sub>
          <b>Быстрые действия из трея:</b> <code>Настройки...</code> · <code>Распознать аудиофайл...</code> · <code>Последние фразы (копировать)</code> (до 10 последних фраз) · <code>Открыть папку записей</code> · <code>Распознать последнюю незавершённую запись</code> · <code>Пауза перехвата</code> · <code>Выход</code>.
        </sub>
      </td>
    </tr>
  </tbody>
</table>

Во время самой диктовки поверх активного окна появляется компактная плавающая мини-панель **без перехвата фокуса** — она показывает уровень микрофона и, если включён переключатель *«Живой текст на плавающей панели»*, распознаваемый текст в реальном времени.

---

## Возможности и защита данных

| Возможность | Как работает |
| :--- | :--- |
| **Гибридная горячая клавиша** | По умолчанию `Ctrl + Win` на Windows, `Option + Command` (`⌥ + ⌘`) на macOS и `Ctrl + Super` на Linux. Поддерживаются режимы **Гибрид** (удержание — Push-to-Talk, короткое нажатие — «свободные руки» с авто-финализацией через 15 минут), **Удержание** и **Переключение**. **`Esc`** отменяет диктовку. На Windows подавляется случайное открытие меню «Пуск», на macOS перехват работает через `CGEventTap`, на Linux — через `XInput2`, опциональный `uaccess` (`evdev`/`uinput`) или CLI. |
| **Языки и пунктуация** | Выбор `Авто (RU + EN)` (по умолчанию, ниже нагрузка на CPU), `RU` или `EN`. Модель `tinyasr` (`en-ru-uk`, Zipformer2) сама расставляет пунктуацию и заглавные буквы; `Silero VAD` отсекает тишину и определяет границы фраз. |
| **Плавающая мини-панель** | Работает поверх активного приложения без перехвата фокуса (`WS_EX_NOACTIVATE` на Windows, `NSWindowStyleMaskNonactivatingPanel` на macOS, на Linux — `gtk4-layer-shell` или запасной режим). Отображает уровень микрофона и живой текст. |
| **Безопасная вставка и история** | Вставка `Ctrl+V` / `Cmd+V` независимо от раскладки клавиатуры с предварительным сохранением и полным восстановлением переносимых форматов буфера обмена (текст, скриншоты/изображения, файлы, HTML/RTF) и маркером `org.nspasteboard.TransientType` на macOS *(на Wayland вставка выполняется вручную через `Ctrl+V`)*. В меню трея доступны последние **10 фраз**. |
| **Расшифровка аудиофайлов** | Откройте *«Распознать аудио…»* в настройках или *«Распознать аудиофайл…»* в трее, перетащите файл в окно или выберите на диске. Поддерживаются **MP3, Opus, M4A (AAC-LC и ALAC), WAV, FLAC, AAC, Ogg Vorbis, AIFF, CAF**, а также совместимые аудиодорожки **MP4, WebM и MKV** *(AMR, WMA и проприетарные форматы диктофонов не поддерживаются)*. Расшифровка идёт в отдельном потоке `tinyasr-import` с пониженным приоритетом CPU поверх общей модели `Arc<Models>` и **не блокирует живую диктовку** (`tinyasr-dictation`). Исходный файл открывается только на чтение; результат можно скопировать или сохранить в UTF-8 `.txt`. |
| **Аварийное восстановление и приватность** | Параллельная запись речи в 16 кГц WAV (`Recordings/` в каталоге данных приложения) с периодическими контрольными точками заголовка — при сбое или обрыве микрофона запись можно дораспознать через *«Распознать последнюю незавершённую запись»*. Незавершённый `draft.json` восстанавливается при старте. Компактный ротируемый лог `app.log` ведётся строго **без записи распознанного текста и аудио**. |
| **Обновление в один клик** | Тихая read-only проверка стабильных релизов на GitHub раз в 24 часа (отключается в Настройках, без телеметрии), проверка наличия файла для текущей ОС, сверка `SHA256SUMS.txt`, ожидание окончания активной диктовки/импорта и атомарная замена `dictor.exe` или `Dictor.app` с сохранением имени файла, настроек и резервным `.bak`-откатом. |

---

## Скачать и запустить

- **Windows 10/11 x64 (в 1 клик):** [`dictor.exe` (GitHub Releases)](https://github.com/sefga/dictor-tinyasr/releases/latest/download/dictor.exe) · зеркало в репозитории: [`dist/dictor.exe`](dist/dictor.exe)
- **macOS Apple Silicon (в 1 клик):** [`Dictor-macos-arm64.dmg`](https://github.com/sefga/dictor-tinyasr/releases/latest/download/Dictor-macos-arm64.dmg) или [`Dictor-macos-arm64.zip`](https://github.com/sefga/dictor-tinyasr/releases/latest/download/Dictor-macos-arm64.zip) *(`Dictor.app`; также собирается одной командой из исходников — см. [Локальная сборка из исходников](#локальная-сборка-из-исходников))*
- **Linux x86_64 (тестовая сборка):** [`linux-v0.4.0-rc.1`](https://github.com/sefga/dictor-tinyasr/releases/tag/linux-v0.4.0-rc.1) (`dictor_0.4.0_amd64.deb` и `Dictor-linux-x86_64.tar.gz`, `glibc 2.39+`); сборка под `glibc 2.35+` и `AppImage` — из исходников скриптом `bash scripts/build-linux.sh` (см. [Локальная сборка из исходников](#локальная-сборка-из-исходников)).
- **Android (тестовая сборка):** [`android-v0.1.0-rc.3`](https://github.com/sefga/dictor-tinyasr/releases/tag/android-v0.1.0-rc.3) — подробности в [android/README.md](android/README.md).
- **Все файлы последнего релиза и контрольные суммы:** [GitHub Releases (`latest`)](https://github.com/sefga/dictor-tinyasr/releases/latest) · [`SHA256SUMS.txt`](https://github.com/sefga/dictor-tinyasr/releases/latest/download/SHA256SUMS.txt) *(включает `LICENSE`, `NOTICE`, `THIRD_PARTY_LICENSES.md` и исходный код)*

### Быстрый старт

- **Windows:** установка не требуется — скачайте `dictor.exe` и запустите (данные и настройки хранятся в `%APPDATA%\TinyASR Desktop`). Поставьте курсор в любое поле ввода, нажмите **`Ctrl + Win`**, говорите — текст вставится автоматически.
- **macOS:** откройте `.dmg` и перетащите `Dictor.app` в папку **Программы** (`/Applications`). Релизный бандл распространяется бесплатно с `ad-hoc` подписью без платной нотаризации Apple, поэтому при скачивании через браузер Gatekeeper в первый раз блокирует запуск *(в macOS 15 Sequoia и новее прежний обход «ПКМ → Открыть» убран)*. Откройте приложение одним из двух способов (памятка также лежит прямо внутри `.dmg` в файле `Как открыть на Mac.txt`):
  1. **Через Системные настройки (без Терминала):** попробуйте открыть `Dictor.app` из «Программ» → нажмите **«Готово» / «ОК»** → перейдите в **Системные настройки → Конфиденциальность и безопасность** → пролистайте вниз и нажмите **«Всё равно открыть»**.
  2. **Через Терминал (1 команда):** откройте **Терминал** и снимите карантинную метку браузера:
     ```bash
     xattr -dr com.apple.quarantine /Applications/Dictor.app
     ```
  После запуска выдайте права **«Микрофон»** и **«Универсальный доступ»** (*Accessibility*). Данные хранятся в `~/Library/Application Support/TinyASR Desktop`.

Настроек и баз рядом с бинарником не создаётся. В каталоге данных приложения хранятся пользовательские настройки, история последних 10 фраз, резервные WAV-записи и технический лог (строго без текста речи).

---

## Нейросеть и стек

| Компонент | Технология / Модель | Детали |
| :--- | :--- | :--- |
| **Язык и UI** | **Rust** + Win32 / Direct2D (Windows) · AppKit via `objc2` (macOS) · GTK4 (Linux) | Чистый нативный код, без Electron, Node.js, Python и сторонних runtime-зависимостей |
| **ASR-движок** | **[`tinyasr`](https://github.com/dkaraush/tinyasr)** (`vendor/tinyasr/`, commit `074a3276`) | Чистый Rust, zero dependencies, SIMD-ускорение на CPU, streaming + 2-pass `beam = 4` |
| **Акустическая модель** | **`en-ru-uk`** (`Zipformer2`, 63M параметров, `int4`) | ~31.9 MiB gzip; встроенная пунктуация и заглавные буквы; обучение на YODAS v3 (`CC BY 3.0`) |
| **Детектор речи (VAD)** | **Silero VAD** (`silero_vad.onnx.gz`) | Автоматическое отсечение тишины и определение границ фраз |
| **Аудиозахват** | **WASAPI** (`cpal`) + **MMCSS `"Audio"`** (Windows) · **CoreAudio** (`cpal`) (macOS) · **ALSA** (`cpal`, Linux) | Выделенный поток предобработки 16 кГц и неблокирующий коллбэк |
| **Декодеры файлов** | **Symphonia** + **`symphonia-opus`** | Чистый Rust без внешней установки FFmpeg |

---

## Оптимизация под слабое железо (Weak / Low-End CPU)

1. **Авто-профиль CPU (`AsrCpuProfile`):** потоки декодера рассчитываются как `(logical_cores - 1).clamp(1, 4)` — как минимум одно ядро всегда остаётся свободным для ОС и захвата звука. На процессорах с `<= 4` логическими ядрами автоматически активируется `low_cpu = true` (более редкие пересчёты во время диктовки, но итоговый текст всё равно проходит через полный `beam = 4`).
2. **Без нагрузки на WASAPI-коллбэк:** аудио-коллбэк работает под MMCSS-приоритетом `"Audio"` без аллокаций и ресемплинга, сбрасывая сырые пакеты в фиксированный пул из 512 буферов (`PACKETS = 512`).
3. **Устойчивость к `buffer underrun/overrun` (`Xrun`):** события `ErrorKind::Xrun` не отменяют диктовку и учитываются в диагностике без потери уже сказанных фраз.
4. **Облегчённый режим `Авто (RU + EN)`:** по умолчанию используется 2-язычный профиль (`ru`, `en`) вместо 3-язычного, что снижает нагрузку на декодер.

---

## Локальная сборка из исходников

В репозитории уже присутствуют исходники `vendor/tinyasr` и сжатые веса моделей в `assets/models/`. Платформенные части разделены через `#[cfg(target_os = ...)]` — при сборке под одну ОС код других не компилируется:

| Слой | Общее ядро | Windows (`x64`) | macOS (`Apple Silicon`) | Linux (`x86_64`) |
| :--- | :--- | :--- | :--- | :--- |
| **Интерфейс (UI)** | `src/ui/icon.rs`, `src/ui/mod.rs`, `src/ui/theme.rs` | `src/ui/windows/` | `src/ui/macos/` | `src/ui/linux/` |
| **Горячие клавиши** | `src/hotkey/state.rs`, `binding.rs` | `src/hotkey/win32_hook.rs` | `src/hotkey/macos_tap.rs` | `src/hotkey/linux.rs` |
| **Системные адаптеры** | `src/asr/`, `src/audio/`, `src/storage/`, `src/app/` | Win32-ветки в `clipboard/paste.rs`, `single_instance.rs`, `autostart.rs` | AppKit/CGEvent-ветки в `clipboard/paste.rs`, `single_instance.rs`, `autostart.rs` | `clipboard/paste/linux.rs`, GTK/Unix/XDG-ветки в `single_instance.rs`, `autostart.rs` |
| **Ресурсы и сборка** | `Cargo.toml`, `build.rs` | `assets/dictor.*`, `assets/app.manifest`, `.cargo/config.toml` | `assets/macos/`, `scripts/build-macos-app.sh` | `packaging/linux/`, `scripts/build-linux.sh` |

### Windows 10/11 x64

Требуются **Rust (MSVC toolchain)** и **Visual Studio Build Tools** с **Windows SDK**. При наличии локального кэша Cargo сборка работает полностью офлайн:

```powershell
cargo check --all-targets --locked --offline
cargo clippy --no-deps --all-targets --locked --offline -- -D warnings
cargo test --release --locked --offline
cargo build --release --locked --offline
```

Результат компиляции: `target\release\dictor.exe` *(при необходимости обновить/скачать веса модели из upstream `tinyasr` отдельно можно через `powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\fetch-models.ps1`)*.

### macOS (Apple Silicon)

Требуются **Xcode Command Line Tools** и **Rust (`aarch64-apple-darwin`)**:

```bash
cargo clippy --no-deps --all-targets --locked -- -D warnings
cargo test --release --locked
bash scripts/build-macos-app.sh           # соберёт dist/Dictor.app
bash scripts/build-macos-app.sh --install # + установит в /Applications/Dictor.app
bash scripts/build-macos-app.sh --package # + упакует .zip и .dmg в dist/
```

При первом запуске на macOS откроется окно настроек с подсказкой для выдачи прав **Специальные возможности** (*Accessibility* — для глобального `CGEventTap` и автовставки `Cmd+V`), а при первой записи система запросит доступ к **Микрофону**. В фоне приложение работает из строки меню (`Menu Bar`), а при открытии «Настроек» или «Распознавания аудио» отображается и в Dock / `Cmd+Tab`.

#### Постоянная подпись релизов `.app` (чтобы при автообновлении не сбрасывались права macOS)

Без платного Apple Developer ID релизы в CI собираются с `ad-hoc` подписью (`-`), из-за чего при каждом обновлении меняется `CDHash` бинарника и macOS сбрасывает разрешение *Accessibility* (`tccutil reset` в апдейтере). Чтобы на вашем Mac (или при публикации с Apple Developer ID) подпись и права сохранялись между обновлениями:

1. Откройте **«Связка ключей» (Keychain Access)** на Mac -> меню **Связка ключей -> Ассистент сертификации -> Создать сертификат…** (`Имя`: например, `Dictor Local Signing`, `Тип`: *Подпись кода* / *Code Signing*) и выставите доверие **«Всегда доверять»** для подписи кода. Либо используйте сертификат `Developer ID Application`.
2. Экспортируйте сертификат вместе с закрытым ключом в файл `cert.p12` с паролем и закодируйте в base64: `base64 -i cert.p12 | pbcopy`.
3. В настройках репозитория на GitHub (**Settings -> Secrets and variables -> Actions**) добавьте секреты:
   - `MACOS_CERT_P12` — содержимое `cert.p12` в base64;
   - `MACOS_CERT_PASSWORD` — пароль от `.p12`;
   - `MACOS_SIGN_IDENTITY` *(необязательно)* — точное имя или SHA-1 сертификата (по умолчанию берётся первый сертификат из импортированного `.p12`).

Если `MACOS_CERT_P12` не задан (например, в форках или PR), workflow продолжает собирать `Dictor.app` с `ad-hoc` подписью.

### Linux x86_64 (`glibc 2.35+`, X11 и Wayland)

Для запуска выберите один формат. Сначала сверьте файл с `SHA256SUMS.txt` из того же релиза (`sha256sum --ignore-missing -c SHA256SUMS.txt` в каталоге с выбранным пакетом). Команды для версии 0.4.0:

- Ubuntu/Debian: `sudo apt install ./dictor_0.4.0_amd64.deb`, затем `dictor --settings` без sudo.
- AppImage: `chmod +x Dictor-linux-x86_64.AppImage` и `./Dictor-linux-x86_64.AppImage --settings`. Если FUSE недоступен, используйте `APPIMAGE_EXTRACT_AND_RUN=1 ./Dictor-linux-x86_64.AppImage --settings`.
- Архив: `tar -xzf Dictor-linux-x86_64.tar.gz` и `./Dictor-linux-x86_64/dictor --settings`. Нужны системные GTK 4.6+ и ALSA; для PipeWire или PulseAudio — соответствующий плагин ALSA.

**Сборка из исходников.** Требуются Rust (`stable`), `build-essential`, `pkg-config`, `libgtk-4-dev`, `libasound2-dev`, `libwayland-dev`, `dpkg-dev`, `file`, `binutils`, `libglib2.0-bin` и `gsettings-desktop-schemas` (для `AppImage` дополнительно `appimagetool`, `libgtk4-layer-shell.so.0` и её лицензия; для сборки вне системных путей задайте `LAYER_SHELL_LIB` и `LAYER_SHELL_LICENSE`, как в CI):

```bash
cargo check --all-targets --locked
cargo clippy --no-deps --all-targets --locked -- -D warnings
cargo test --release --locked
bash scripts/build-linux.sh           # соберёт .tar.gz, .deb и .AppImage в dist/
```

На чистой Ubuntu 22.04 поддерживается целевой предел `glibc 2.35`. На более новых дистрибутивах (например, Ubuntu 24.04) для локальной проверки можно передать `--allow-newer-glibc`, а без `appimagetool` — `--optional-appimage`. Пакеты, собранные с `--allow-newer-glibc`, не предназначены для публикации.

**Права и управление на Wayland:**
- По умолчанию на Linux используется сочетание **`Ctrl + Super`**.
- На **X11** глобальный перехват (`XInput2`) и вставка (`XTest`) работают сразу без дополнительной настройки.
- На **Wayland** (GNOME, KDE Plasma, Sway, Hyprland) для Push-to-Talk/Hybrid и отмены по `Esc` предусмотрено опциональное правило `udev` с `TAG+="uaccess"` (`packaging/linux/70-dictor.rules`) — доступ выдаётся **только активной локальной сессии** без добавления пользователя в группу `input`. **Все процессы этого пользователя, не только Диктор, смогут читать нажатия клавиш и имитировать ввод**:
  - включение: кнопка **«Включить доступ (uaccess)»** в Настройках либо `sudo /usr/share/dictor/setup-input.sh install`;
  - для переносимого архива вместо `/usr/share/dictor/setup-input.sh` используйте `./setup-input.sh` из распакованного каталога;
  - отзыв: кнопка **«Отозвать доступ»** в Настройках либо `sudo /usr/share/dictor/setup-input.sh remove`.
- На Wayland целевое окно нельзя надёжно проверить, поэтому Диктор **не посылает Ctrl+V**. Вставьте фразу вручную; если буфер недоступен в фоне, используйте «Копировать последнюю фразу» в Настройках. При копировании вручную старое содержимое буфера не восстанавливается.
- Без подтверждения активной локальной сессии через `systemd-logind` Диктор не открывает `evdev`. Если доступен портал GlobalShortcuts, в нём можно назначить переключение записи. При отказе остаются кнопки и CLI. После отзыва `uaccess` для полного сброса прав может понадобиться повторный вход.
- **Без прав `evdev`/`uinput`:** можно назначить системные горячие клавиши DE/WM на команды `dictor --toggle`, `dictor --start`, `dictor --stop`, `dictor --cancel`, `dictor --settings`.
- **Чистый Debian GNOME без расширения AppIndicator:** если хост трея недоступен, при запуске автоматически открывается окно Настроек со всеми действиями меню. В `.deb` указано `Recommends: gnome-shell-extension-appindicator, libgtk4-layer-shell0, pipewire-alsa | pulseaudio`.
- **Данные и автозапуск:** профиль хранится в `$XDG_DATA_HOME/TinyASR Desktop/` (или `~/.local/share/TinyASR Desktop/`), автозапуск — в `$XDG_CONFIG_HOME/autostart/dictor.desktop` (для AppImage сохраняется постоянный путь `$APPIMAGE`).

Дополнительная проектная документация: [Импорт аудио](specs/dictor-next.md) · [Спецификация диктовки](specs/001-tinyasr-desktop/spec.md) · [Устойчивость и слабые ПК](specs/002-resilience-and-weak-cpu/spec.md) · [Порт для macOS](specs/003-macos-port/spec.md) · [Параллельный импорт файлов](specs/004-concurrent-file-import/spec.md) · [Безопасное обновление и Accessibility на macOS](specs/005-safe-update-and-accessibility/spec.md) · [Обновление в один клик](specs/006-one-click-updater/spec.md) · [Единый современный UI](specs/007-modern-minimal-ui/spec.md) · [Паритет UI на macOS](specs/008-macos-ui-parity/spec.md) · [Порт для Linux](specs/011-linux-port/spec.md).

---

## English Summary (for search & global users)

**Dictor** is a **Rust-based** (`100% native Rust + Win32/Direct2D/WASAPI` on Windows, `AppKit/CGEvent/CoreAudio` on macOS, and `GTK4/ALSA` on Linux), single-binary offline speech-to-text & audio transcription app for **Windows 10/11 x64**, **macOS (Apple Silicon)**, and **Linux x86_64**, powered by **[tinyasr](https://github.com/dkaraush/tinyasr)** (**Zipformer2 `en-ru-uk`**, 63M params, `int4`) and **Silero VAD**.

- **One-click download**: [Windows x64 (`dictor.exe`)](https://github.com/sefga/dictor-tinyasr/releases/latest/download/dictor.exe) · [macOS Apple Silicon (`Dictor-macos-arm64.dmg`)](https://github.com/sefga/dictor-tinyasr/releases/latest/download/Dictor-macos-arm64.dmg) · [macOS ZIP](https://github.com/sefga/dictor-tinyasr/releases/latest/download/Dictor-macos-arm64.zip) · [Linux test build (`linux-v0.4.0-rc.1`)](https://github.com/sefga/dictor-tinyasr/releases/tag/linux-v0.4.0-rc.1) · [Android test APK (`android-v0.1.0-rc.3`)](https://github.com/sefga/dictor-tinyasr/releases/tag/android-v0.1.0-rc.3) · [All release assets](https://github.com/sefga/dictor-tinyasr/releases/latest) *(on macOS 15+, ad-hoc release builds require either **System Settings → Privacy & Security → Open Anyway** or `xattr -dr com.apple.quarantine /Applications/Dictor.app` on first launch — see `Как открыть на Mac.txt` inside the `.dmg`)*
- **Zero dependencies**: single portable ~37 MiB `dictor.exe` on Windows (static CRT `+crt-static`, no `VCRUNTIME140.dll`) and self-contained `Dictor.app` on macOS (system frameworks only; no Python, no Electron, no GPU/CUDA required).
- **Built for weak / low-end CPUs**: reserves at least 1 CPU core for OS/audio (`threads = (cores - 1).clamp(1, 4)`), automatically enables `low_cpu` mode on `<= 4` logical cores while preserving full `beam = 4` finalization, defaults to `Auto (RU + EN)` for lower decoder load, and uses high-priority audio capture (`MMCSS "Audio"` on Windows, lock-free packet pooling across platforms) to survive `Xrun` bursts without losing speech.
- **Data-safe & offline**: incremental WAV checkpointing + crash recovery, 15-minute hands-free cap, multi-format clipboard snapshot/restore (preserves screenshots/files/HTML/RTF), and pure-Rust offline file transcription via `Symphonia` (`MP3`, `Opus`, `M4A`, `WAV`, `FLAC`, `AAC`, `OGG`, `AIFF`, `CAF`, `MP4`, `WebM`, `MKV`).
- **Screenshots above**: captured on Windows (`v0.3.2`).
- **License**: **GNU GPL v3.0 or later** (`GPL-3.0-or-later`).

---

## Участники (Contributors)

- **[@dumatel42](https://github.com/dumatel42)** — нативный порт Dictor для macOS Apple Silicon (PR #1).
- **[@antonstu](https://github.com/antonstu)** — диагностика и анализ первопричины критического падения `NSPasteboard.accessBehavior` на macOS 14.7.1 и ошибки проверки артефактов обновления ([Issue #3](https://github.com/sefga/dictor-tinyasr/issues/3)).

---

## Лицензирование и сторонние компоненты

Проект **Диктор (`tinyasr-desktop`)** распространяется на условиях **[GNU General Public License v3.0 or later (`GPL-3.0-or-later`)](LICENSE)**, поскольку использует и включает исходный код и веса моделей **[tinyasr](https://github.com/dkaraush/tinyasr)** (`GPL-3.0-or-later`).

При распространении скомпилированных сборок (`dictor.exe` / `Dictor.app` / пакеты Linux) и исходного кода соблюдены все требования используемых лицензий:

| Компонент | Лицензия | Источник и примечание |
| :--- | :--- | :--- |
| **Dictor (`tinyasr-desktop`)** | `GPL-3.0-or-later` | Полный исходный код в этом репозитории и архивах релизов — [LICENSE](LICENSE), [NOTICE](NOTICE) |
| **tinyasr + веса `en-ru-uk.tzf.gz`** | `GPL-3.0-or-later` | [dkaraush/tinyasr](https://github.com/dkaraush/tinyasr) (commit `074a3276`), исходники в [`vendor/tinyasr/`](vendor/tinyasr/LICENSE); модели обучены преимущественно на [ESPnet YODAS v3](https://huggingface.co/datasets/espnet/yodas3) (`CC BY 3.0`) |
| **Silero VAD (`silero_vad.onnx.gz`)** | `MIT` | [snakers4/silero-vad](https://github.com/snakers4/silero-vad), `Copyright (c) 2020-present Silero Team` |
| **Symphonia** и **`symphonia-opus`** | `MPL-2.0` | [pdeljanov/Symphonia](https://github.com/pdeljanov/Symphonia), [symphonia-opus](https://crates.io/crates/symphonia-opus) — согласно MPL-2.0 (раздел 3.3) приведены ссылки на исходный код зафиксированных в `Cargo.lock` версий |
| **`cpal`**, **`windows-rs`**, **`objc2`**, **`crossbeam-channel`** и прочие Rust-крейты | `Apache-2.0`, `MIT`, `BSD-2/3-Clause`, `Unicode-3.0`, `Zlib`, `0BSD`, `Unlicense` | Полный список пакетов из `Cargo.lock`, уведомление `CC BY 3.0` (`matching.go` в `crossbeam-channel`) и полные тексты лицензий собраны в [`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md) |

---

## Ключевые слова и хэштеги

`#tinyasr` `#zipformer` `#zipformer2` `#silerovad` `#silero-vad` `#rust` `#rustlang` `#rust-based` `#speechtotext` `#speech-to-text` `#speechrecognition` `#asr` `#offlineasr` `#offline-speech-recognition` `#voice-dictation` `#dictation` `#russian` `#english` `#windows` `#win32` `#macos` `#applesilicon` `#appkit` `#coreaudio` `#linux` `#gtk4` `#lowendpc` `#weak-cpu` `#cpu-inference` `#no-gpu` `#single-binary` `#symphonia` `#dictor`
