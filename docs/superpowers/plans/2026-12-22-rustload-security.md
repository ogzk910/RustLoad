# RustLoad Security Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Добавить в RustLoad отключаемые защиты: блокировку исполняемых файлов при добавлении, локальную проверку Microsoft Defender и расчёт SHA-256 после завершения.

**Architecture:** Настройки `SecuritySettings` живут в `Config` и передаются в движок через `EngineConfig`/`UpdateSettings`. Чистые функции проверки расширений и Defender вынесены в `src/safety.rs`. Движок фильтрует опасные файлы в `PendingAdd` и после завершения запускает фоновые проверки, результаты возвращает через отдельный канал и кладёт в `TorrentView.safety`. UI показывает метку «Опасно», результаты проверок и кнопку копирования хешей.

**Tech Stack:** Rust 1.100 (edition 2024), eframe/egui 0.38, librqbit 9.1, sha2 0.11 (через `update::sha256_file`), windows-sys 0.101, egui_kittest.

**Spec:** `docs/superpowers/specs/2026-12-22-rustload-security-design.md`

## Global Constraints

- Новые тексты на русском и английском через `pick(lang, ru, en)`; без длинных тире и восклицательных знаков.
- Настройки по умолчанию: все три защиты включены; старые `config.json` без `security` читаются с включёнными защитами.
- Проверки только локальные: никаких сетевых запросов, VirusTotal и отправки хешей.
- Опасные расширения: `exe msi msp bat cmd com scr pif ps1 psm1 vbs vbe js jse wsf wsh hta lnk url reg dll cpl msc jar`, без учёта регистра.
- Defender: только Windows, `MpCmdRun.exe -Scan -ScanType 3 -File <папка> -DisableRemediation`; коды 0 = чисто, 2 = угроза, иначе ошибка; нет `MpCmdRun.exe` = недоступен.
- В тестах движка `engine_config` отключает `scan_after_complete` и `verify_checksums`, чтобы не запускать Defender и не хешировать файлы; `block_executables` остаётся `true`.
- Сетка настроек: строки по 60 px, чекбоксы через `settings_checkbox`, ключи `block_executables`, `verify_checksums`, `scan_after_complete`.

## Review Focus

- Торрент, где все файлы опасные: после подтверждения показывается «Не выбран ни один файл», загрузка не стартует и папка не остаётся.
- `only_files`: если в торренте есть опасный файл, а все безопасные выбраны, в `librqbit` уходит `Some(индексы)`, а не `None` (иначе скачается и опасный).
- Имена с несколькими расширениями и путями: `report.exe.txt` и `folder.exe/readme.txt` не считаются опасными, `TOOLS/SETUP.EXE` считается.
- Проверка после завершения запускается один раз; при удалении торрента во время проверки пришедший результат игнорируется без паники; при повторном запуске завершённые торренты не хешируются заново.
- Копирование хешей: буфер обмена недоступен или пустой список — показывается ошибка, приложение не падает; для нескольких файлов копируются все строки `"<sha256>  <имя>"`.
- Defender вернул угрозу: в мета-строке красный текст и баннер с именем торрента, даже если хеши ещё считаются.

---

### Task 1: `safety.rs` и `SecuritySettings` в конфиге

**Files:** `src/safety.rs` (новый), `src/lib.rs`, `src/store.rs`, `src/bin/rustload.rs`, `src/app_ui.rs` (только литералы `Config` в тестах)

**Interfaces:**
- `pub fn is_dangerous_file(name: &str) -> bool`
- `pub fn interpret_defender_exit(code: Option<i32>) -> CheckState` (`Some(0) => Clean`, `Some(2) => Threats`, иначе `Failed`)
- `pub fn scan_with_defender(path: &Path) -> CheckState` (Windows ищет `MpCmdRun.exe`, на остальных ОС возвращает `Unavailable`)
- `store::SecuritySettings { block_executables: bool, scan_after_complete: bool, verify_checksums: bool }`, `Default` — все `true`
- `Config.security: SecuritySettings` с `#[serde(default)]`

- [ ] Написать падающие тесты в `src/safety.rs`: `setup.exe`, `TOOLS/SETUP.EXE`, `a.bat`, `x.ps1` опасны; `report.exe.txt`, `folder.exe/readme.txt`, `readme`, `.exe` (скрытый файл без имени) не опасны; `interpret_defender_exit(Some(0)) == Clean`, `Some(2) == Threats`, `Some(1)` и `None` == `Failed`. Тест `store.rs`: старый JSON без `security` даёт `SecuritySettings::default()` (все `true`), roundtrip сохраняет изменённые значения.
- [ ] Прогнать `cargo test --lib safety store` и убедиться, что тесты не компилируются/падают.
- [ ] Создать `src/safety.rs` (константа расширений, `is_dangerous_file` по последнему сегменту после `/` и `\`, расширение после последней точки непустое), подключить `pub mod safety;` в `src/lib.rs`. Временно определить `CheckState` в `src/model.rs` (используется и в Task 3): `pub enum CheckState { Running, Clean, Threats, Unavailable, Failed }`.
- [ ] Реализовать `scan_with_defender`: `#[cfg(windows)]` ищет `%ProgramFiles%\Windows Defender\MpCmdRun.exe`, затем каталоги `%ProgramData%\Microsoft\Windows Defender\Platform\*\MpCmdRun.exe` (выбрать последний по имени каталога); запускает команду с `-DisableRemediation`, код возврата разбирает через `interpret_defender_exit`; ошибка запуска или отсутствие файла — `Unavailable`.
- [ ] Добавить `SecuritySettings` и `Config.security` в `src/store.rs`, обновить все литералы `Config` (`store.rs`, `src/bin/rustload.rs`, `app_ui.rs::test_config`).
- [ ] `cargo test --lib safety store`, `cargo clippy --all-targets -- -D warnings`, коммит `feat: add safety helpers and security settings`.

### Task 2: Блокировка исполняемых файлов в движке

**Files:** `src/model.rs`, `src/engine.rs`, `src/bin/rustload.rs`, `src/app_ui.rs` (литералы `PendingFileView`/`PendingAddView` в тестах)

**Interfaces:**
- `PendingFileView { ..., dangerous: bool }`, `PendingAddView { ..., block_executables: bool }`
- `EngineConfig.security: SecuritySettings`
- `EngineCommand::UpdateSettings { speed: SpeedSettings, language: Language, security: SecuritySettings }`
- `PendingFile { ..., dangerous: bool }`, `PendingAdd::view(&self, block_executables: bool) -> PendingAddView`
- `fn effective_selection(files: &[PendingFile], block: bool) -> (Vec<usize>, bool)` — индексы к скачиванию и признак «выбраны все файлы»

- [ ] Тесты в `src/engine.rs`: `effective_selection` с `setup.exe` + `readme.txt`: при `block=true` и обоих `selected=true` возвращает `([readme_index], false)`, при `block=false` — `([..], true)`; если опасный выбран, а безопасный снят — пустой список. Тест `read_pending_torrent` на маленьком торренте с `setup.exe` и `readme.txt` (создать через `librqbit::create_torrent`, без сети): при `block=true` у `setup.exe` `dangerous=true, selected=false`, у `readme.txt` `dangerous=false, selected=true`; при `block=false` оба выбраны. Тест `PendingAdd::view(true).block_executables` и `dangerous`.
- [ ] Прогнать тесты, убедиться в падении.
- [ ] В `read_pending_torrent(..., block_executables: bool)` и в `spawn_magnet_lookup` (параметр `block_executables`, передаётся из `prepare_magnet` как `self.security.block_executables`) заполнять `dangerous` и `selected = !(block && dangerous)`.
- [ ] `set_pending_file`: игнорировать `selected=true` для опасного файла при включённой блокировке; `set_pending_all(true)`: пропускать опасные; `confirm_add`: использовать `effective_selection` для `only_files` и проверки пустого выбора (`only_files = if all_selected { None } else { Some(selected) }`).
- [ ] Прокинуть `SecuritySettings`: `EngineConfig`, поле `Engine.security`, ветка `UpdateSettings` (обновляет `self.speed`, `self.language`, `self.security`), вызовы в `src/bin/rustload.rs`; в тестовом `engine_config` — `block_executables: true, scan_after_complete: false, verify_checksums: false`.
- [ ] Обновить литералы в тестах `app_ui.rs` (`dangerous: false`, `block_executables: false`).
- [ ] `cargo test --lib engine app_ui`, `cargo clippy --all-targets -- -D warnings`, коммит `feat: block executable files in new downloads`.

### Task 3: Проверки после завершения (SHA-256 и Defender)

**Files:** `src/model.rs`, `src/engine.rs`, `src/app_ui.rs`, `src/tray.rs`, `src/model.rs` (тесты)

**Interfaces:**
- `pub struct FileDigest { pub name: String, pub sha256: String }`
- `pub enum HashCheck { Running, Ready(Vec<FileDigest>), Failed }`
- `pub struct SafetyView { pub scan: Option<CheckState>, pub hashes: Option<HashCheck> }` (`Default`)
- `TorrentView.safety: SafetyView`
- Внутри `engine.rs`: `SafetyOutcome { info_hash, result }`, `SafetyResult::{Scan(CheckState), Hashes(HashCheck)}`, `Row.safety`, `Row.checks_started`, `Engine.safety_tx`, `Engine.security`
- `Engine::start_safety_checks(&mut self)` (вызывается в `tick` после `apply_auto_pauses`), `Engine::finish_safety(&mut self, outcome: SafetyOutcome)`

- [ ] Тесты `model.rs`/`tray.rs`/`app_ui.rs`: обновить литералы `TorrentView` полем `safety: SafetyView::default()`. В `engine.rs` тест `completes_hash_check_and_reports_digest`: локальный сидер с одним файлом (по образцу существующих тестов), `engine_config` с `verify_checksums: true`, после завершения дождаться `safety.hashes == Some(HashCheck::Ready(_))`, сверить `sha256` с `crate::update::sha256_file` скачанного файла; `safety.scan` остаётся `None`. Второй тест: при `verify_checksums: false` после завершения `safety.hashes == None`.
- [ ] Прогнать, убедиться в падении.
- [ ] Добавить типы в `model.rs` и поле `TorrentView.safety`; в `engine.rs` заполнять `safety: row.safety.clone()` в `publish_snapshot`.
- [ ] В `run_engine` создать канал `safety_tx`/`safety_rx`, добавить ветку `tokio::select!` с `engine.finish_safety(outcome)`, положить `safety_tx` в `Engine`.
- [ ] `files_to_hash(data_dir: &Path, record: &TorrentRecord) -> Result<Vec<(String, PathBuf)>>`: прочитать кеш торрента, `torrent_from_bytes`, `validate`, перебрать `iter_file_details().enumerate()`, пропустить padding и не входящие в `only_files`, путь `record.output_folder.join(filename)`.
- [ ] `start_safety_checks`: для строк с `handle`, `stats.finished`, `!checks_started` (и `handle.is_some()`), поставить `checks_started = true`; если `security.verify_checksums` — `hashes = Some(Running)` и `spawn_blocking` считает `crate::update::sha256_file` по каждому файлу (ошибка списка или чтения → `Failed`), отправляет `SafetyOutcome`; если `cfg!(windows) && security.scan_after_complete` — `scan = Some(Running)` и `spawn_blocking` вызывает `safety::scan_with_defender(&record.output_folder)`.
- [ ] В `finish_safety` найти строку по `info_hash` (если нет — выйти), обновить поле; при `Scan(Threats)` поставить `Banner::error` с текстом «Microsoft Defender нашёл угрозу в «{name}». Не открывайте скачанные файлы» / «Microsoft Defender found a threat in "{name}". Do not open the downloaded files»; вызвать `publish_snapshot`.
- [ ] В `initialize` для восстановленных строк выставить `checks_started = handle.as_ref().is_some_and(|h| h.stats().finished)`, `safety: SafetyView::default()`; для новых строк в `confirm_add` — `checks_started: false`, `safety: SafetyView::default()`.
- [ ] `cargo test --lib engine model tray app_ui`, `cargo clippy --all-targets -- -D warnings`, коммит `feat: verify downloads with SHA-256 and Defender after completion`.

### Task 4: Раздел «Безопасность» в настройках

**Files:** `src/app_ui.rs`, `src/app.rs`

**Interfaces:**
- `SettingsDraft` поля `block_executables: bool`, `scan_after_complete: bool`, `verify_checksums: bool`; `SettingsDraft::from_config` заполняет из `config.security`.
- `app.rs::save_settings` собирает `SecuritySettings`, пишет в `self.config.security`, передаёт в `UpdateSettings`.
- `app.rs::choose_language` передаёт `security: self.config.security.clone()` в `UpdateSettings`.

- [ ] Тест `settings_button_opens_modal_and_saves_draft`: найти чекбоксы «Блокировать исполняемые файлы», «Проверять контрольные суммы», на Windows «Проверять антивирусом после завершения» (через `scroll_to_me()`), кликнуть каждый, после «Сохранить» проверить, что в `SaveSettings` все три `false`; по умолчанию из `test_config()` все три `true`. Тест `save_settings`-пути в `app.rs` (если есть готовый харнесс) или проверка `SecuritySettings` в `store.rs` — достаточно UI-теста и теста сериализации из Task 1.
- [ ] Прогнать тест, убедиться в падении.
- [ ] Добавить поля в `SettingsDraft`, `from_config`, `save_settings`, `choose_language`, `UpdateSettings` в обоих местах `app.rs`.
- [ ] В `draw_settings_modal` после строки UPnP добавить `ui.add_space(16.0)`, заголовок «Безопасность» / «Security» и три `settings_checkbox` (ключи `block_executables`, `verify_checksums`, `scan_after_complete`; последний под `if cfg!(windows)`), тексты из спецификации.
- [ ] `cargo test --lib app_ui app store`, `cargo clippy --all-targets -- -D warnings`, коммит `feat: add security settings section`.

### Task 5: UI добавления, мета-строка, копирование хешей

**Files:** `src/clipboard.rs`, `src/icons.rs`, `assets/icons/copy.svg`, `src/app_ui.rs`, `src/app.rs`

**Interfaces:**
- `clipboard::write_text(text: &str) -> bool`
- `UiAction::CopyText(String)`; `RowAction::CopyText(String)`
- `Icon::Copy` (в `Icon::ALL`, всего 17 иконок)
- `app_ui.rs`: `pending_file_row(..., file: &PendingFileView, blocked: bool, ...)`, `fn safety_parts(safety: &SafetyView, lang: Language) -> (Vec<String>, bool)`, `fn hash_copy_text(safety: &SafetyView) -> Option<String>`

- [ ] Тесты `app_ui.rs`: (1) `pending_add_blocks_dangerous_files`: `PendingAddView` с `block_executables: true`, файлами `setup.exe` (`dangerous: true, selected: false`) и `readme.txt`; клик по `setup.exe` не даёт `TogglePendingFile`, клик по `readme.txt` даёт; кнопка показывает «Выбрать все», а не «Снять все». (2) `completed_row_shows_safety_and_copies_hash`: `TorrentView` со статусом `Completed`, `safety.hashes = Ready(vec![FileDigest{ name, sha256: "ab".repeat(32) }])`, `scan = Some(Clean)`; мета-строка содержит «Defender: чисто» и «SHA-256: abababababab…»; кнопка «Скопировать SHA-256» отправляет `UiAction::CopyText("abab…  name")`. (3) `safety_parts` для `Threats` возвращает признак опасности, для `Running` — «проверяем…».
- [ ] Прогнать, убедиться в падении.
- [ ] `clipboard.rs`: `write_text` (Windows: `OpenClipboard`/`EmptyClipboard`/`GlobalAlloc(GMEM_MOVEABLE)`/`SetClipboardData(CF_UNICODETEXT)`; macOS `pbcopy`; Linux `wl-copy` → `xclip` → `xsel`; при любой ошибке `false`).
- [ ] `icons.rs`: `Icon::Copy`, `ALL: [Icon; 17]`, рисование двух скруглённых прямоугольников (передний 4,4,12,12,r2; задний открытый контур от 8,8 до 20,20); `assets/icons/copy.svg` в стиле набора; обновить `docs/BRAND.md` (17 иконок, `copy`).
- [ ] `draw_add_modal`: `blocked = pending.block_executables && file.dangerous`; в `pending_file_row` при `blocked` не активировать, рисовать красную метку «Опасно» / «Dangerous» перед размером и добавить её в tooltip; `all_selected` считать только по неблокированным файлам.
- [ ] `row_meta`: для `Completed` и `Seeding` добавить части из `safety_parts` через « · »; при угрозе цвет `pal.danger`. Для `Completed` при готовых хешах в `buttons` добавить кнопку `Icon::Copy` с подписью «Скопировать SHA-256» / «Copy SHA-256» (также для `Seeding` и `Paused` с готовыми хешами), `RowAction::CopyText(hash_copy_text(...))` → `UiAction::CopyText`.
- [ ] `app.rs`: обработать `UiAction::CopyText(text)`: `clipboard::write_text`, баннер «Скопировано в буфер обмена» / «Copied to clipboard» или ошибка «Не удалось скопировать» / «Could not copy».
- [ ] `cargo test --lib app_ui clipboard icons app`, `cargo clippy --all-targets -- -D warnings`, коммит `feat: show safety results and copy file hashes`.

### Task 6: Документация, снимки и полная проверка

**Files:** `README.md`, `README.en.md`, `PRIVACY.md`, `CHANGELOG.md`, `CHANGELOG.en.md`, `tests/snapshots/app-settings-*.png`

- [ ] Обновить снимки: `$env:UPDATE_SNAPSHOTS='1'; cargo test --lib app_ui::tests::snapshots` (на Windows), затем обычный прогон теста снимков без переменной.
- [ ] README (ru/en): пункт о защите загрузок в возможностях; PRIVACY.md: `config.json` хранит настройки безопасности, проверка Defender и SHA-256 выполняются локально и ничего не отправляют; CHANGELOG (ru/en): раздел `Unreleased` с добавленными защитами.
- [ ] `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.
- [ ] Проверить `git status` (не коммитить `promo/` и посторонние файлы), коммит `docs: document download security features`.
