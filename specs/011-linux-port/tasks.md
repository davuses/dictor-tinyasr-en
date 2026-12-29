# Tasks: Диктор для Linux 0.4.0

**Input**: [spec.md](spec.md), [plan.md](plan.md), [data-model.md](data-model.md), [контракты](contracts/linux.md), [приёмка](quickstart.md). До снятия [блокера](IMPLEMENTATION_GATE.md) и утверждения плана не начинать T001. Все пути от корня проекта. `[P]` — можно параллельно в пределах этапа после его предпосылок. Каждое поле в обратных кавычках реализовать по `data-model.md`.

## Phase 1: Setup

- [X] T001 Добавить Linux-only зависимости в Cargo.toml и Cargo.lock (FR-01, FR-14); проверить разрешение зависимостей на базе 22.04 и отсутствие Linux-библиотек в деревьях других целей.
- [X] T002 [P] В scripts/build-linux.sh задать проверку версии glibc, наличия системных библиотек и встроенных моделей (FR-01, FR-02); воспроизвести диагностику отсутствующей зависимости.

## Phase 2: Foundational

- [X] T003 В src/main.rs, src/app/coordinator.rs и src/ui/{mod,linux/mod}.rs добавить Linux-вход, GTK main context и WakeHandle (FR-01, FR-02, NFR-01); проверить загрузку моделей без сети и обработку события из рабочего потока.
- [X] T004 В src/app/coordinator.rs проверить и связать `Session.phase`, `Session.id` из data-model.md с командами UI и хоткея (FR-03, FR-06, NFR-03); тесты запоздалого результата, паузы, повторного старта и отмены.
- [X] T005 [P] В tests/linux_port.rs задать тесты выбора доступных механизмов при отсутствии портала, прав, хоста трея, XWayland и layer-shell (FR-04, FR-07, FR-09); проверить, что отсутствие функций не выдаётся за полный режим.

## Phase 3: US1 — диктовка (P1)

**Самостоятельная проверка**: SC-01 и SC-02, сначала X11, затем Wayland с выданными правами.

- [X] T006 [P] [US1] В src/hotkey/linux.rs добавить тесты событий для `UserConfig.hotkey`, `UserConfig.trigger_mode`, `UserConfig.hold_threshold_ms` по data-model.md (FR-03); проверить 299/300/301 мс, автоповтор, Esc, обе раскладки, лимит в тесте src/app/coordinator.rs.
- [X] T007 [P] [US1] В src/clipboard/paste/linux.rs задать тесты `Delivery.owner` по data-model.md (FR-05, FR-06, NFR-03); симулировать смену цели, чужое копирование, задержку и отказ записи.
- [X] T008 [US1] В src/hotkey/{mod,binding,linux}.rs реализовать PlatformKeyboardHook с XInput2 и evdev, перевод Super, фильтрацию собственных событий и отзыв при блокировке (FR-03, NFR-02); пройти T006 и проверить отсутствие зависших клавиш.
- [X] T009 [P] [US1] В src/ui/linux/overlay.rs реализовать слой, неактивирующее X-окно и уведомления (FR-04, NFR-03); проверить курсор, индикатор, отключение текста и запрет невидимой записи.
- [X] T010 [P] [US1] В src/audio/chime.rs воспроизвести START_WAV/STOP_WAV через cpal без блокировки записи (FR-04); проверить выключенные сигналы и недоступное устройство вывода.
- [X] T011 [US1] В src/clipboard/paste.rs и src/clipboard/paste/linux.rs подключить selection, data-control, XTest и uinput, реализовать `Delivery.owner` по data-model.md (FR-05, FR-06, NFR-03); пройти T007 и матрицу MIME SC-02.
- [X] T012 [US1] В src/app/coordinator.rs и src/ui/linux/settings.rs связать `UserConfig.language_mode`, `UserConfig.input_device_id`, `Session.id` по data-model.md с захватом и одноразовой доставкой (FR-02, FR-05, FR-06); проверить tests/asr_smoke.rs, тишину и копирование без истории.

## Phase 4: US2 — рабочее окружение (P1)

**Самостоятельная проверка**: SC-03 на чистом GNOME Wayland без расширения и доступа к устройствам ввода.

- [X] T013 [P] [US2] В src/app/single_instance.rs описать тестами протокол из contracts/linux.md (FR-08, NFR-02); проверить чужой UID, длинный адрес, устаревший сокет, занятый lock, ошибочные и повторные команды.
- [X] T014 [US2] В src/main.rs, src/app/single_instance.rs и src/app/coordinator.rs добавить пять команд, защиту Unix IPC и диспетчеризацию до загрузки второй модели (FR-08); пройти T013 и два одновременных запуска.
- [X] T015 [P] [US2] В packaging/linux/{70-dictor.rules,postinst,postrm,setup-input.sh} подготовить согласуемую настройку uaccess и удаление только своих правил (FR-07, NFR-02); проверить отказ, повторное применение, ACL, отзыв и смену сессии.
- [X] T016 [US2] В src/hotkey/linux.rs и src/ui/linux/settings.rs подключить портал, подсказки CLI, мастер pkexec и ручную инструкцию (FR-03, FR-07, NFR-02); при запрете проверить переключение без ложной поддержки удержания и Esc.
- [X] T017 [P] [US2] В src/storage/autostart.rs реализовать XDG desktop entry и постоянный путь AppImage (FR-11); тесты включения, отключения и экранирования пробелов, кавычек и `%`.
- [X] T018 [US2] В src/ui/linux/tray.rs и src/app/coordinator.rs подключить ksni, историю и все TrayAction, отслеживать потерю хоста (FR-09); проверить паузу, возобновление, отсутствие трея и выход.
- [X] T019 [US2] В src/ui/linux/settings.rs реализовать все настройки и дублирование меню, тест микрофона и смену темы (FR-09, FR-10, FR-11); сверить `UserConfig.hotkey`, `UserConfig.trigger_mode`, `UserConfig.hold_threshold_ms`, `UserConfig.input_device_id`, `UserConfig.language_mode` по data-model.md после перезапуска, проверить SC-03.

## Phase 5: US3 — восстановление и импорт (P2)

**Самостоятельная проверка**: SC-04 на контрольных файлах и тестовой записи.

- [X] T020 [P] [US3] В tests/linux_port.rs проверить `HistoryStore.items`, `Import.phase` и `Session.phase` по data-model.md (FR-11, FR-12, FR-13); проверить 11 фраз, выключенную историю, отмену, повреждённый файл и независимость результатов.
- [X] T021 [US3] В src/app/coordinator.rs и src/ui/linux/settings.rs подключить восстановление draft/WAV, папку записей и `HistoryStore.items` по data-model.md (FR-11, FR-12, NFR-01); проверить сбой, отключение микрофона и заполненный диск без ложного успеха.
- [X] T022 [US3] В src/ui/linux/import.rs и src/app/coordinator.rs реализовать `Import.phase` по data-model.md, выбор, DnD, отмену и экспорт (FR-13, NFR-03); подтвердить неизменность оригинала, UTF-8 и повтор после ошибки.
- [X] T023 [P] [US3] В src/asr/worker.rs понизить приоритет только Linux-потока импорта, сохранить общие модели (FR-13); проверить три завершённые диктовки, пока импорт активен.

## Phase 6: US4 — установка и обновление (P2)

**Самостоятельная проверка**: SC-05 в чистых тестовых профилях, без публикации.

- [X] T024 [P] [US4] В tests/update_smoke.rs задать сценарии для `Install.kind` по data-model.md (FR-15, NFR-01); проверить 24 ч, отключение, имя целевой версии, откат и отсутствие подмены системного файла.
- [X] T025 [US4] В src/update/{mod,transport}.rs реализовать `Install.kind` по data-model.md и HTTPS с проверкой SHA-256 (FR-15, NFR-01); отвергнуть неверную сумму, дубликат записи, небезопасный редирект и предварительную версию.
- [X] T026 [US4] В src/update/apply.rs и src/app/coordinator.rs добавить ожидание простоя, безопасное извлечение, исполнимость, замену, откат и ссылку для deb (FR-15); проверить T024, сбой запуска, отсутствие записи и сохранность профиля.
- [X] T027 [P] [US4] В packaging/linux/{control,dictor.desktop,dictor.svg,AppRun} и scripts/build-linux.sh собрать три артефакта по contracts/linux.md (FR-01, FR-14); проверить зависимости и установку на Ubuntu 22.04, состав и SHA256SUMS.txt.
- [X] T028 [US4] В .github/workflows/ci.yml и .github/workflows/release.yml добавить Linux jobs, проверку ABI и артефакты в общий манифест (FR-14); проверить на тестовой сборке отсутствие потери файлов Windows/macOS.

## Phase 7: Polish & Cross-Cutting Concerns

- [X] T029 Согласовать 0.4.0 в Cargo.toml, Cargo.lock, README.md, CHANGELOG.md и THIRD_PARTY_LICENSES.md (FR-01, FR-07, FR-14, FR-15); сверить имена, условия распространения библиотек, установку, отзыв прав и ограниченные режимы.
- [ ] T030 Выполнить quickstart.md и записать результаты SC-01–06 в specs/011-linux-port/verification.md (FR-14, NFR-01, NFR-02, NFR-03); приложить результаты Linux, Windows, macOS, Android, перечислить непроверенные случаи. Без фактической проверки не ставить PASS.

## Dependencies & Execution Order

T001–002 → T003–005 → US1 → US2 → US3 → US4 → T029–030. Тестовые контракты писать перед реализацией; при необходимости использовать тестовые адаптеры. Общие файлы править последовательно. T014 после T013, T016 после T014–015, T019 после T018, T021–022 после T020, T025–026 после T024, T028 после T027. Версию T029 установить перед окончательным прогоном упаковки T030.

## Parallel Example: User Story 1

Сначала T006 и T007 в разных модулях; затем T008, T009, T010 и T011 независимо после их тестовых предпосылок. T012 объединяет результаты.

## Implementation Strategy

Первый сквозной срез — офлайн-диктовка из US1. Не считать его релизом: обязательны также управление без специальных прав, восстановление, импорт и проверка трёх установок. После всех задач — сверка со спецификацией, затем фактическая приёмка. Публикация не входит в разрешение на реализацию.

## Phase 8: Convergence

- [X] T031 [US1] В src/app/coordinator.rs и src/clipboard/paste/linux.rs исключить ожидание буфера в GTK и ложное подтверждение передачи X11; проверить пять MIME и смену владельца на изолированном дисплее per FR-05, FR-06, NFR-03 (partial).
- [X] T032 [US1] В src/main.rs и src/ui/linux/overlay.rs загрузить gtk4-layer-shell до libwayland при наличии и сохранить запасную панель без библиотеки per FR-04 (partial).
- [X] T033 [US4] В src/update/mod.rs, src/update/apply.rs, src/storage/autostart.rs и tests/update_smoke.rs исключить чужой APPIMAGE и временный mount из автостарта/обновления, проверить экранирование Exec per FR-11, FR-15 (partial).
- [X] T034 [US2] В src/hotkey/linux.rs и src/ui/linux/settings.rs исключить запуск подменяемого соседнего файла через pkexec и блокировку GTK при запросе доступа, уточнить инструкции переносимых сборок per FR-07, NFR-02 (partial).
- [X] T035 [US4] В .github/workflows/{ci,release}.yml, scripts/build-linux.sh и README.md проверить X11 в CI, версии, состав и условия публикации всех форматов per FR-14, SC-05 (partial).

## Phase 9: Convergence

- [ ] T036 [US1] Закрыть разрыв по автовставке Wayland: в src/clipboard/paste/linux.rs и src/app/coordinator.rs подтвердить надёжную цель, отпускание модификаторов и владение буфером для каждого поддерживаемого протокола; только при таких гарантиях разрешить одну вставку и восстановление. Без гарантий оставить ручной режим, не считать его паритетом. Провести живые SC-01 и SC-02 перед закрытием T030 per FR-05, FR-06, NFR-03 (partial).
