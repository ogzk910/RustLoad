# RustLoad Improvements Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Добавить magnet-ссылки и вставку из буфера, видимую раздачу, очередь загрузок, сетевые настройки, локализацию установщика, очистку брандмауэра, подготовку подписи и чистку тестовых хвостов.

**Architecture:** Расширяем существующие `model → engine → app/app_ui` без новых слоёв. Настройки хранятся в `Config`, движок применяет очередь и отдачу в `publish_snapshot`, сетевые параметры читает при создании сессии. Magnet разрешается через `librqbit` `list_only` и попадает в общий `PendingAdd`. Установщик получает `Language` и локализует тексты. Подпись включается переменными окружения в `scripts/build.ps1` и release workflow.

**Tech Stack:** Rust 1.100 (edition 2024), eframe/egui 0.38, librqbit 9.1, windows-sys 0.101, PowerShell, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-21-rustload-improvements-design.md`

## Global Constraints

- Windows 10/11 x64, без прав администратора для основных функций.
- Дизайн: палитра, шрифты Onest и IBM Plex Mono, сетка 4 px, скругление 8/14/16/18, без длинных тире и восклицательных знаков в UI-текстах.
- RU/EN для всех новых текстов; установщик тоже двуязычный.
- Сетевые настройки применяются после перезапуска; порт по умолчанию 42413, при явном занятом порте свободный порт и баннер.
- Очередь по умолчанию `0` (без ограничения); FIFO; активные загрузки не вытесняются.
- Подпись не использует самоподписанный сертификат в итоговых артефактах; без сертификата сборка пропускает подпись.
- Проверка обновлений не меняется.

## Review Focus

- Magnet без пиров: ожидание не зависает, отмена и таймаут возвращают управление.
- Очередь после перезапуска и смены лимита: пользовательская пауза не путается с очередью.
- Раздача: уведомление о завершении срабатывает при переходе в `Seeding`, а не только в `Completed`.
- Сеть: занятый явный порт и неверный прокси не ломают запуск без понятного сообщения.
- Установщик: английский язык не показывает русские ошибки; удаление не зависает при отказе UAC.

---

### Task 1: Настройки сети и лимит очереди в конфиге

**Files:** `src/store.rs`, `src/app_ui.rs`, `src/app.rs`, `src/bin/rustload.rs`, `src/engine.rs`

**Interfaces:**
- `NetworkSettings { listen_port: Option<u16>, proxy_url: Option<String>, upnp: bool }` (Default upnp=true).
- `SpeedSettings.max_active_downloads: u32`.
- `Config.network: NetworkSettings`.
- `SettingsDraft` fields `queue_limit`, `listen_port`, `proxy_url`, `upnp`.
- `EngineConfig.network: NetworkSettings`.

- [ ] Тесты `store.rs`: старый JSON без новых полей читается с `upnp=true`, `max_active_downloads=0`; санитизация порта/прокси.
- [ ] Добавить поля в `SpeedSettings`/`Config`, `NetworkSettings::sanitized`.
- [ ] UI настроек: строки очереди и раздела «Сеть», валидация в `app.rs` (`parse_queue_limit`, `parse_port`, `parse_proxy`), ошибки RU/EN.
- [ ] `EngineConfig.network`, `session_options` использует `upnp/proxy`, `open_session` учитывает явный порт; тесты.
- [ ] `cargo test --lib store engine app_ui`, коммит.

### Task 2: Видимая раздача

**Files:** `src/model.rs`, `src/engine.rs`, `src/app_ui.rs`, `src/tray.rs`, `src/taskbar.rs`, `src/icons.rs`, `assets/icons/upload.svg`, `docs/BRAND.md`

**Interfaces:**
- `TorrentStatus::Seeding`.
- `TorrentView { ..., upload_speed_bps: u64, uploaded_bytes: u64 }`.
- `RawStats { ..., upload_speed_bps: u64 }`.
- `Icon::Upload`.

- [ ] `model.rs`: `derive_status` возвращает `Seeding` для finished+live; тесты.
- [ ] `engine.rs`: заполнять скорость/объём отдачи в snapshot; `has_live_rows` сохраняет тики; тесты.
- [ ] `icons.rs` + SVG `upload`; `app_ui.rs`: строка `Seeding` (плитка, скорость отдачи, «Раздаётся · рейтинг · отдано», действия).
- [ ] `tray.rs`/`taskbar.rs`: `Seeding` считается завершённой загрузкой для уведомления и прогресса 100%; тесты.
- [ ] Обновить снимки и тесты строк, коммит.

### Task 3: Очередь загрузок

**Files:** `src/model.rs`, `src/engine.rs`, `src/app_ui.rs`, `src/tray.rs` (если статусы), `src/app.rs`

**Interfaces:**
- `TorrentStatus::Queued`.
- `Row { queued: bool, queue_order: u64, ... }`.
- `reconcile_queue(&mut self)` и чистая `plan_queue(...)` для тестов.

- [ ] `model.rs`: добавить `Queued`, `is_active` его не включает; тесты.
- [ ] `engine.rs`: FIFO-планировщик, пауза/возобновление по слотам, вызовы после команд и тиков, сохранение `record.paused` как намерения пользователя; юнит-тесты планировщика и интеграционный сценарий с лимитом 1.
- [ ] `app_ui.rs`: статус «В очереди», мета-строка, действия паузы/папки/удаления; тесты.
- [ ] Обновить снимки и тесты строк, коммит.

### Task 4: Magnet-ссылки, буфер обмена и ассоциация

**Files:** `Cargo.toml`, `src/clipboard.rs` (новый), `src/lib.rs`, `src/model.rs`, `src/ipc.rs`, `src/bin/rustload.rs`, `src/engine.rs`, `src/app.rs`, `src/app_ui.rs`, `src/install.rs`, `assets/uninstall.ps1`

**Interfaces:**
- `TorrentSource::{File(PathBuf), Magnet(String)}` и `parse_torrent_source(&str) -> Option<TorrentSource>`.
- `EngineCommand::AddSources(Vec<TorrentSource>)`.
- `PendingMagnetView` в snapshot; `EngineCommand::CancelMagnet`.
- `clipboard::read_text() -> Option<String>`.
- `UiAction::PasteMagnet`.

- [ ] `Cargo.toml`: features `Win32_System_DataExchange`.
- [ ] `clipboard.rs` + чистые тесты разбора magnet/путей.
- [ ] IPC переводит на строковые источники; args/bin принимают magnet.
- [ ] `engine.rs`: async резолв magnet через `AddTorrent::Url` + `list_only`, таймаут 90с, отмена, преобразование в `PendingTorrent`; тесты парсинга и ошибок.
- [ ] `app.rs`/`app_ui.rs`: кнопка «Вставить magnet», `Ctrl+V`, экран ожидания с отменой; тесты экшенов.
- [ ] `install.rs` + `uninstall.ps1`: регистрация `magnet:` с бэкапом/откатом и удалением только своего обработчика; тесты.
- [ ] Снимки, коммит.

### Task 5: Локализация установщика и чистка текстов

**Files:** `src/setup_ui.rs`, `src/bin/rustload-setup.rs`, `src/install.rs`

- [ ] `SetupState.lang`, выбор языка из конфига/системы, RU/EN строки всех экранов.
- [ ] `InstallRequest.language`, локализованные пользовательские ошибки `install.rs`; обновить тесты.
- [ ] Английский тест `setup_ui` и тест `launch_error` на обоих языках; коммит.

### Task 6: Брандмауэр при удалении

**Files:** `assets/uninstall.ps1`, `src/install.rs` (тестовые env)

- [ ] Функция очистки правил с `Program` на `\rustload.exe` через повышенный скрытый PowerShell; пропуск при тестовых env; ошибки не ломают удаление.
- [ ] Проверка синтаксиса PowerShell и тест удаления с `RUSTLOAD_TEST_SKIP_FIREWALL=1`; коммит.

### Task 7: Подпись сборки

**Files:** `scripts/sign-file.ps1` (новый) или `scripts/build.ps1`, `.github/workflows/release.yml`, `README.md`

- [ ] `scripts/build.ps1`: поиск signtool, PFX/thumbprint env, подпись app → pack → подпись setup → sha256; ошибки при неполной конфигурации, пропуск без env.
- [ ] Release workflow: секреты `RUSTLOAD_SIGN_PFX_BASE64`, `RUSTLOAD_SIGN_PFX_PASSWORD`, временный PFX и очистка; без секретов предупреждение.
- [ ] Локальный тест на временном самоподписанном сертификате, затем удалить сертификат и пересобрать без него; README; коммит.

### Task 8: Тестовые папки, дампы и финальная проверка

**Files:** `Cargo.toml`, `src/test_support.rs`, `src/app_ui.rs` (snapshots test), `CHANGELOG.md`, `CHANGELOG.en.md`, `README.md`, `docs/BRAND.md`

- [ ] `Win32_System_ErrorReporting`; WER-исключение и `SetErrorMode` для тестового exe в snapshot-тесте.
- [ ] `TempDir`: уборка мёртвых PID и пустого корня; удалить текущие хвосты `rustload-tests` и `rustload-*.dmp`.
- [ ] Обновить документацию и changelog.
- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`; release-сборка, живые проверки magnet/раздачи/очереди/сети, установка/удаление, Defender, живые скриншоты; коммит.
