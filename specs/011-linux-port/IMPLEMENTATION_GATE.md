# Согласование: Диктор для Linux 0.4.0

**APPROVED · 2026-12-29 · Constitution 1.4.0 ratified by user («Реализуй спецификацию»)**

[Спецификация](spec.md) · [План](plan.md) · [30 задач](tasks.md) · [Приёмка](quickstart.md)

Предлагается настольный Диктор для Linux x86_64: офлайн-диктовка и безопасная вставка на X11/Wayland, управление при отказе в правах, восстановление и параллельный импорт, три формата установки с обновлением. Текущая работа ограничена документацией и состоянием Spec Kit. Код, сборки и действующая конституция не изменены.

## Решение владельца

1. Утвердить ли предложенную ниже поправку, разрешающую Linux? Пока она не принята и не внесена отдельно, CHK013 открыт, реализация заблокирована.
2. Утвердить ли [план](plan.md), перечисленные файлы и запуск T001–T030 **после** внесения поправки и повторного анализа без блокеров? Согласие только на поправку не означает согласия на код.

## Поправка к конституции

Предложение для `.specify/memory/constitution.md`: 1.3.0 → 1.4.0 (MINOR, добавление платформы; дата принятия — фактическая дата утверждения). Основание: согласованный порт требует собственного перечня системных интеграций и проверок. Влияние: конституция, спецификация 011, будущие README, лицензии, CI и выпуск. Ограничения Windows, macOS и Android сохраняются.

- В Technical & Distribution Constraints удалить Linux из исключений и добавить Linux x86_64, glibc 2.35+, X11 и Wayland, форматы tar.gz, deb и AppImage, цели проверки из quickstart.
- I: на Linux разрешить нативные системные GTK4, ALSA, D-Bus, X11, Wayland, layer-shell и системные средства установки и выдачи прав, а также их согласованную поставку в AppImage. Обе модели в бинарнике, распознавание без сети и внешнего сервиса.
- II: распространить на Linux только настольное исключение для проверки и загрузки официальных релизов с возможностью отключения фоновых запросов. Не передавать речь, нажатия, текст и идентификаторы устройства.
- III: для Linux закрепить Ctrl+Super, гибридное управление, Esc, неактивирующую панель и восстановление буфера при доступных полномочиях. При запрете — явное ограничение, безопасное управление и ручное копирование вместо скрытого обхода разрешений.
- IV–V: закрепить профиль XDG, отсутствие данных возле бинарника, проверку ELF, ABI, пакетов и фактическую приёмку на X11/Wayland.

## Итог анализа Spec Kit

|ID|Категория|Степень|Источник|Решение|
|---|---|---|---|---|
|C1|Конституция|CRITICAL|1.3.0, I–II и явное исключение Linux против FR-01, FR-14–15|До реализации принять отдельную поправку и повторить проверку.|

18 из 18 требований покрыты, задач без требований нет. Нет дублирующих требований или незаполненных уточнений. Один блокер C1. Наличие доступа к устройствам не гарантирует управления фокусом в нативном Wayland. Проверка на реальном GNOME Wayland и доступность layer-shell на базовом дистрибутиве — риски приёмки, не подтверждённые возможности. Не считать запасной режим полным паритетом.

|Требование|Задачи|Критерий|
|---|---|---|
|FR-01|T001, T002, T003, T027, T029|SC-01, SC-05|
|FR-02|T002, T003, T012|SC-01, SC-06|
|FR-03|T004, T006, T008, T016|SC-01|
|FR-04|T005, T009, T010|SC-01, SC-03|
|FR-05|T007, T011, T012|SC-02|
|FR-06|T004, T007, T011, T012|SC-02|
|FR-07|T005, T015, T016, T029|SC-03|
|FR-08|T013, T014|SC-03|
|FR-09|T005, T018, T019|SC-03|
|FR-10|T019|SC-03|
|FR-11|T017, T019, T020, T021|SC-03, SC-04|
|FR-12|T020, T021|SC-04|
|FR-13|T020, T022, T023|SC-04|
|FR-14|T001, T027, T028, T029, T030|SC-05, SC-06|
|FR-15|T024, T025, T026, T029|SC-05|
|NFR-01|T003, T021, T024, T025, T030|SC-06|
|NFR-02|T008, T013, T015, T016, T030|SC-03, SC-06|
|NFR-03|T004, T007, T009, T011, T022, T030|SC-01, SC-02, SC-04|

## Scope Lock — предлагаемые файлы реализации

Это исчерпывающий список для будущей фазы IMPLEMENTING, не текущее разрешение. Поправка оформляется до неё отдельным решением. Для иных путей требуется пересогласование. Не менять `android/`, `vendor/`, `wispflow/`, `архив/`, модели, исходники платформенных UI Windows/macOS; не публиковать релиз.

- `Cargo.toml`
- `Cargo.lock`
- `src/main.rs`
- `src/app/coordinator.rs`
- `src/app/single_instance.rs`
- `src/asr/worker.rs`
- `src/audio/chime.rs`
- `src/clipboard/paste.rs`
- `src/clipboard/paste/linux.rs`
- `src/hotkey/mod.rs`
- `src/hotkey/binding.rs`
- `src/hotkey/linux.rs`
- `src/storage/autostart.rs`
- `src/ui/mod.rs`
- `src/ui/linux/mod.rs`
- `src/ui/linux/overlay.rs`
- `src/ui/linux/tray.rs`
- `src/ui/linux/settings.rs`
- `src/ui/linux/import.rs`
- `src/update/mod.rs`
- `src/update/transport.rs`
- `src/update/apply.rs`
- `tests/linux_port.rs`
- `tests/update_smoke.rs`
- `packaging/linux/70-dictor.rules`
- `packaging/linux/postinst`
- `packaging/linux/postrm`
- `packaging/linux/setup-input.sh`
- `packaging/linux/control`
- `packaging/linux/dictor.desktop`
- `packaging/linux/dictor.svg`
- `packaging/linux/AppRun`
- `scripts/build-linux.sh`
- `.github/workflows/ci.yml`
- `.github/workflows/release.yml`
- `README.md`
- `CHANGELOG.md`
- `THIRD_PARTY_LICENSES.md`
- `specs/011-linux-port/verification.md`

## Задачи

Полное описание и зависимости — [tasks.md](tasks.md). Все 30 задач ожидают разрешения.

- Сборочная база: T001, T002.
- Запуск и события: T003, T004, T005.
- Диктовка: T006, T007, T008, T009, T010, T011, T012.
- Интеграция рабочего стола: T013, T014, T015, T016, T017, T018, T019.
- Восстановление и импорт: T020, T021, T022, T023.
- Пакеты и обновление: T024, T025, T026, T027, T028.
- Документация и приёмка: T029, T030.

## Обязательная проверка

```sh
cargo check --all-targets --locked
cargo clippy --no-deps --all-targets --locked -- -D warnings
cargo test --release --locked
cargo build --release --locked
file target/release/dictor
readelf -h -V target/release/dictor
ldd target/release/dictor
bash scripts/build-linux.sh
cd dist
tar -tzf Dictor-linux-x86_64.tar.gz
dpkg-deb -I dictor_0.4.0_amd64.deb
./Dictor-linux-x86_64.AppImage --appimage-extract
sha256sum -c SHA256SUMS.txt
```

Дополнительно обязательны [живая матрица SC-01–06, проверка ELF внутри пакетов и регрессии других ОС](quickstart.md). До выполнения статус всех SC — NOT VERIFIED. После реализации — сверка всех задач с фактическим поведением и запись доказательств в verification.md и состояние Spec Kit.
