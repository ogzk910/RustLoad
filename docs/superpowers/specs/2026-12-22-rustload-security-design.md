# RustLoad: проверка файлов после завершения (SHA-256 и Microsoft Defender)

Дата: 22.12.2026
Статус: согласовано

## 1. Зачем

Торрент-протокол гарантирует только то, что скачанные байты совпадают с описанными в торренте. Он не защищает от вредоносного `setup.exe` внутри раздачи. Нужна локальная проверка скачанных файлов, которая по умолчанию выключена и включается в настройках.

## 2. Границы

Входит:

- раздел «Безопасность» в настройках с одним переключателем «Проверять файлы после завершения» (по умолчанию выключен), сохраняемым в `config.json`;
- расчёт SHA-256 скачанных файлов после завершения и копирование хешей;
- локальная проверка скачанной папки Microsoft Defender после завершения (Windows);
- русские и английские тексты, тесты, снимки, README/PRIVACY/CHANGELOG.

Не входит:

- блокировка, скрытие или исключение файлов из загрузки: приложение не мешает скачивать любые файлы торрента;
- VirusTotal и любые сетевые проверки: хеши и файлы никуда не отправляются;
- карантин и открытие файлов из RustLoad: приложение открывает только папку;
- повторные проверки после перезапуска.

## 3. Решения

### 3.1. Настройки

`SecuritySettings { check_after_complete: bool }`, по умолчанию `false`. Поле `Config.security` с `#[serde(default)]`: старые конфиги получают выключенную проверку. `SettingsDraft` получает поле `check_after_complete`, `EngineConfig` и `EngineCommand::UpdateSettings` — `SecuritySettings`, движок применяет их сразу.

UI: раздел «Безопасность» / «Security» после «Сеть» с одним чекбоксом «Проверять файлы после завершения» / «Check files after completion» и подсказкой «Считать SHA-256 скачанных файлов и проверять их Microsoft Defender в Windows» / «Compute SHA-256 of downloaded files and scan them with Microsoft Defender on Windows».

### 3.2. Проверка после завершения

`SafetyView { scan: Option<CheckState>, hashes: Option<HashCheck> }` в `TorrentView`; `CheckState::{Running, Clean, Threats, Unavailable, Failed}`, `HashCheck::{Running, Ready(Vec<FileDigest>), Failed}`, `FileDigest { name, sha256 }`.

- `TorrentRecord.finished` (`#[serde(default)]`) сохраняется, когда торрент завершился. При восстановлении `Row.checks_started = record.finished`, поэтому завершённые при прошлом запуске торренты не хешируются и не сканируются заново.
- `tick` вызывает `start_safety_checks`: для каждого завершённого торрента без флага и с `handle` один раз запускает проверку, если `security.check_after_complete` включён. Каждому запуску выдаётся токен (`Row.safety_token`), который возвращается в `SafetyOutcome`; `finish_safety` игнорирует результат, если токен не совпадает (торрент удалили и добавили заново). После обновления вызывается `publish_snapshot`.
- SHA-256: список выбранных не-padding файлов берётся из кешированного `.torrent` (`only_files` учитывается), пути — `output_folder.join(filename)`. Хеши считаются в `spawn_blocking` через существующий `update::sha256_file`. Ошибка чтения любого файла даёт `Failed`.
- Defender: `safety::scan_with_defender(path)` ищет `MpCmdRun.exe` в `%ProgramFiles%\Windows Defender` или в последней версии `%ProgramData%\Microsoft\Windows Defender\Platform\*\`, запускает `-Scan -ScanType 3 -File <папка> -DisableRemediation` в `spawn_blocking`. Код возврата 0 — `Clean`, 2 — `Threats`, остальное — `Failed`; нет `MpCmdRun.exe` — `Unavailable`. На macOS/Linux проверка Defender не запускается, считается только SHA-256.
- При `Threats` движок ставит баннер-ошибку «Microsoft Defender нашёл угрозу в «…». Не открывайте скачанные файлы». Баннер-ошибка из снапшота показывается приоритетнее локального информационного баннера.
- При выходе из приложения рантайм движка завершается с `shutdown_timeout(500 ms)`, чтобы закрытие окна не ждало конца проверки Defender или хеширования.

### 3.3. Отображение и копирование

- В мета-строке `Completed` и `Seeding` (и `Paused` с готовыми результатами) добавляются результаты: «Defender: чисто / проверяем… / угроза / недоступен / ошибка» и «SHA-256: <12 символов>…» для одного файла или «SHA-256: N файлов». При угрозе цвет строки `danger`.
- В действиях строки при готовых хешах появляется кнопка с иконкой копирования (`Icon::Copy`, `assets/icons/copy.svg`). Она отправляет `UiAction::CopyText` со строками `"<sha256>  <имя>"`; `app.rs` пишет в буфер через `clipboard::write_text` и показывает баннер «Скопировано в буфер обмена» или ошибку.

## 4. Файлы

- `src/safety.rs` (новый), `src/lib.rs`, `src/model.rs`, `src/store.rs`.
- `src/engine.rs`: настройки, `start_safety_checks`, `finish_safety`, канал результатов, токены, `finished` в записи.
- `src/app_ui.rs`: раздел настроек, мета-строка и кнопка копирования, `SettingsDraft`, `UiAction::CopyText`.
- `src/app.rs`, `src/bin/rustload.rs`: сохранение настроек, передача `SecuritySettings`, обработка копирования.
- `src/clipboard.rs`: `write_text`; `src/icons.rs`, `assets/icons/copy.svg`, `docs/BRAND.md`.
- `README.md`, `README.en.md`, `PRIVACY.md`, `CHANGELOG.md`, `CHANGELOG.en.md`.
- Тесты и снимки: `src/safety.rs`, `src/store.rs`, `src/engine.rs`, `src/app_ui.rs`, `tests/snapshots/app-settings-*.png`.

## 5. Проверка

- `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.
- Юнит-тесты: коды возврата Defender, старые конфиги с выключенной проверкой, roundtrip настройки, мета-строка, приоритет баннеров и копирование.
- E2E движка: после завершения при включённой настройке считается SHA-256, совпадающий с файлом; после перезапуска завершённый торрент не проверяется заново.
- Снимки настроек обновляются через `UPDATE_SNAPSHOTS=1`.
