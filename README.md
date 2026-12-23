<p align="center">
  <img src="assets/icon-256.png" width="112" height="112" alt="Логотип RustLoad">
</p>

<h1 align="center">RustLoad</h1>

<p align="center">Нативный торрент-клиент для Windows, macOS и Linux, который открывает <code>.torrent</code> и magnet-ссылки и сразу начинает загрузку.</p>

<p align="center">
  <a href="LICENSE"><img alt="Лицензия MIT" src="https://img.shields.io/badge/license-MIT-0B1114"></a>
  <img alt="Windows, macOS и Linux" src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-0B1114">
  <img alt="Rust 1.100+" src="https://img.shields.io/badge/rust-1.100%2B-0B1114">
  <a href="https://www.donationalerts.com/r/ogzk"><img alt="Поддержать автора" src="https://img.shields.io/badge/%D0%BF%D0%BE%D0%B4%D0%B4%D0%B5%D1%80%D0%B6%D0%B0%D1%82%D1%8C-%D0%B0%D0%B2%D1%82%D0%BE%D1%80%D0%B0-FF7A59"></a>
</p>

<p align="center"><a href="README.en.md">English</a> · Русский</p>

![RustLoad: нативный торрент-клиент для Windows, macOS и Linux](docs/rustload-overview.png)

## Что это

RustLoad открывает `.torrent` файлы и magnet-ссылки, показывает загрузки со скоростью и прогрессом и работает в Windows, macOS и Linux. В сборке для Windows есть системный трей, уведомления, прогресс на панели задач и автообновление. Работает без прав администратора, аккаунтов, телеметрии и рекламы.

## Возможности

- Magnet-ссылки и `.torrent`: кнопка, перетаскивание, `Ctrl+O`, двойной клик, вставка из буфера и обработчик `magnet:`. Перед добавлением можно выбрать папку назначения и файлы.
- Загрузка и раздача: пауза, продолжение, повтор, лимиты скорости, видимая раздача после 100%, остановка после ratio или завершения.
- Очередь: настройка «Одновременно скачивать», порядок добавления и восстановление очереди, пауз и прогресса после перезапуска.
- Сеть: порт прослушивания, SOCKS5-прокси и UPnP. Сетевые параметры применяются после перезапуска.
- Проверка файлов после завершения (по умолчанию выключена): в разделе «Безопасность» настроек можно включить расчёт SHA-256 скачанных файлов и локальную проверку папки Microsoft Defender в Windows.
- Трей и уведомления в сборке для Windows: сворачивание в трей при активной загрузке, уведомление о завершении и прогресс на кнопке панели задач.
- Русский и английский интерфейс, светлая и тёмная темы, автозапуск при входе в систему, запуск свёрнутым в трей в Windows.
- Автообновление в сборке для Windows: проверка версии, загрузка установщика с проверкой SHA-256 и окно «Что нового» после обновления. В macOS и Linux кнопка обновлений открывает страницу релизов.
- Установщик для Windows: ярлыки на Рабочем столе и в меню «Пуск», ассоциации `.torrent` и `magnet:`, запись в «Установка и удаление программ», удаление с очисткой ассоциаций и правил брандмауэра.
- Движок `librqbit`: DHT, трекеры, TCP и uTP, UPnP, fastresume и автопрофиль под железо.

## Скриншоты

| Главное окно | Выбор папки и файлов |
| --- | --- |
| ![Главное окно](docs/screenshots/app-dark.png) | ![Выбор папки и файлов](docs/screenshots/add-dark.png) |

| Настройки | Установщик |
| --- | --- |
| ![Настройки](docs/screenshots/settings-dark.png) | ![Установщик](docs/screenshots/setup-dark.png) |

Светлая тема и остальные экраны лежат в [docs/screenshots](docs/screenshots).

## Установка

### Windows x64

1. Скачайте `RustLoad-Setup-windows-x64.exe` из раздела [Releases](../../releases).
2. Запустите установщик. Права администратора не нужны.
3. Отметьте нужные пункты: ассоциации `.torrent` и `magnet:`, ярлыки, запуск после установки и проверку обновлений при запуске.
4. Нажмите «Установить». Если включён автозапуск, установщик откроет RustLoad и закроется сам.

Если Windows сохраняет другой обработчик для `.torrent`, установщик предупредит об этом на последнем экране. Язык установщика следует языку Windows или сохранённому языку RustLoad.

Файлы установки по умолчанию: `%LOCALAPPDATA%\Programs\RustLoad`. Данные и журнал: `%LOCALAPPDATA%\RustLoad`. Загрузки: `%USERPROFILE%\Downloads\RustLoad`; папку можно сменить в приложении.

Повторный запуск `RustLoad-Setup-windows-x64.exe` при уже установленном RustLoad открывает экран удаления. Удаление убирает файлы программы, ярлыки, ассоциации `.torrent` и `magnet:`, правила брандмауэра для `rustload.exe` и запись удаления. Загрузки и данные в `%LOCALAPPDATA%\RustLoad` остаются на месте. Если в сборке задана форма обратной связи, после удаления установщик откроет её в браузере.

Портативный вариант без установки: `RustLoad-windows-x64.exe`.

### macOS

1. Скачайте `RustLoad-macos-universal.zip` из раздела [Releases](../../releases), распакуйте и переместите `RustLoad.app` в «Программы».
2. Приложение собрано без сертификата Apple Developer ID, поэтому при первом запуске откройте его через правую кнопку мыши и «Открыть» или разрешите в «Настройки → Конфиденциальность и безопасность».
3. Данные и журнал: `~/Library/Application Support/RustLoad`. Загрузки: `~/Downloads/RustLoad`.

Сборка универсальная: работает на Apple Silicon и Intel.

### Linux x64

1. Скачайте `RustLoad-linux-x64.tar.gz` из раздела [Releases](../../releases) и распакуйте:
   ```bash
   tar -xzf RustLoad-linux-x64.tar.gz
   ./rustload
   ```
2. Нужен графический сеанс с OpenGL (X11 или Wayland).
3. Данные и журнал: `$XDG_DATA_HOME/RustLoad` или `~/.local/share/RustLoad`. Загрузки: `~/Downloads/RustLoad`.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org). Сборки для Windows собираются в GitHub Actions и подписываются через SignPath после ручного подтверждения релиза. До одобрения заявки в SignPath Foundation они публикуются без подписи. Сборка для macOS подписана только ad-hoc подписью, сборка для Linux не подписана.

- [CODE_SIGNING.md](CODE_SIGNING.md): политика подписи, роли, процесс сборки и локальная подпись.
- [PRIVACY.md](PRIVACY.md): какие данные передаются при работе приложения и проверке обновлений.

Проверяйте SHA-256 скачанного файла по файлу `.sha256` рядом с ним. Пока сборка для Windows не подписана, Защитник Windows может пометить `rustload.exe` как `Trojan:Win32/Bearfoos.B!ml`; при совпадении суммы файл можно отправить в Microsoft как false positive. Ошибка установщика 225 означает, что Защитник заблокировал запуск: разрешите файл и нажмите «Повторить».

## Обновления

В сборке для Windows приложение проверяет последний релиз на GitHub при запуске (если это включено) и по кнопке «Проверить обновления» в настройках. Если версия новее, в строке инструментов появляется кнопка «Обновить»: она скачивает `RustLoad-Setup-windows-x64.exe` и `.sha256`, проверяет сумму, запускает установщик в тихом режиме `--update`, заменяет `rustload.exe` и `uninstall.ps1`, обновляет запись удаления и перезапускает приложение с флагом `--whats-new`. После перезапуска один раз открывается окно «Что нового».

В сборках для macOS и Linux в настройках показывается кнопка «Открыть релизы», которая открывает страницу релизов GitHub в браузере.

Репозиторий для проверки обновлений задаётся переменной `RUSTLOAD_UPDATE_REPO` при сборке (в GitHub Actions это `${{ github.repository }}`). Для локальной сборки значение по умолчанию: `ogzk910/RustLoad`.

## Трей и закрытие окна

В сборке для Windows, если при закрытии окна есть активная загрузка, RustLoad сворачивается в системный трей и показывает уведомление. Загрузка продолжается в фоне. В меню значка трея есть скорость, «Пауза загрузок» или «Продолжить загрузки», «Открыть приложение» и «Выход». Без активных загрузок закрытие окна завершает приложение. В сборках для macOS и Linux трей пока не поддерживается, закрытие окна завершает приложение.

## Под капотом

RustLoad написан на Rust без WebView2, Node.js и Python, не меняет системные настройки и не устанавливает драйверы.

- Движок и интерфейс работают в отдельных потоках. Сессия `librqbit`, DHT и её потоки создаются лениво при добавлении первого торрента.
- В видимом окне снимок обновляется 4 раза в секунду, в свёрнутом окне и трее один раз в секунду, без перерисовки в трее.
- Release-сборка использует `opt-level = 3`, LTO, один codegen unit и `panic = "abort"`.

Скорость загрузки зависит от раздачи, трекеров и сети.

## Сборка

Нужны Rust 1.100 или новее, Visual Studio Build Tools в Windows или системные библиотеки X11/Wayland в Linux. Pillow нужен только для пересборки значков.

```powershell
cargo test
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 -NoSign
```

Для сборки приложения без установщика на любой платформе:

```bash
cargo test --lib -- --skip snapshots
cargo build --release --bin rustload
```

Результаты сборки для Windows:

- `dist\RustLoad-Setup-windows-x64.exe`: установщик
- `dist\RustLoad-windows-x64.exe`: переносной запуск без установки
- `dist\RustLoad-Setup-windows-x64.exe.sha256`: контрольная сумма установщика

Пересобрать значок и `assets\logo.svg` из исходной геометрии:

```powershell
python scripts\generate_icon.py
```

Сквозная проверка реальной установки и удаления в профиль текущего пользователя Windows:

```powershell
cargo test --release install::tests::real_install_and_uninstall_roundtrip -- --ignored
```

Тест устанавливает приложение в `%LOCALAPPDATA%\Programs\RustLoad`, меняет ассоциацию `.torrent` в `HKCU` и запускает `uninstall.ps1`, поэтому запускайте его осознанно.

## Структура проекта

- `src/engine.rs`: движок `librqbit`, очередь загрузок, восстановление, автопрофиль, лимиты, правило сидирования, выбор файлов и пауза всех.
- `src/app.rs`, `src/app_ui.rs`: окно приложения, действия, отрисовка настроек, обновлений, «Что нового» и kittest-снимки.
- `src/i18n.rs`, `src/changelog.rs`: русский и английский языки, определение языка системы и разбор списка изменений.
- `src/update.rs`, `src/startup.rs`, `src/taskbar.rs`: проверка и загрузка обновлений с GitHub, автозапуск и прогресс на кнопке панели задач.
- `src/chrome.rs`, `src/brand.rs`, `src/icons.rs`, `src/theme.rs`: окно без системной рамки, логотип, иконки и палитра.
- `assets/brand/` и `assets/icons/`: векторные мастера логотипа «Поток» и набора системных SVG-иконок.
- `src/tray.rs`, `src/tray_menu.rs`: значок трея, собственное меню со скруглённой карточкой, уведомления о завершении и открытие ссылок.
- `src/install.rs`, `src/payload.rs`, `src/setup_ui.rs`, `src/bin/rustload-setup.rs`: установщик Windows, тихий режим обновления и payload с SHA-256.
- `src/ipc.rs`: передача путей уже запущенному экземпляру с токеном и проверкой протокола.
- `scripts/build.ps1`, `scripts/sign-file.ps1`, `scripts/generate_icon.py`: сборка, локальная подпись и генерация графики.
- `tests/snapshots`: эталонные снимки интерфейса.
- `docs/BRAND.md`: логотип, палитра, типографика и причины визуальных решений.
- `docs/rustload-overview.png`: обзорная инфографика для README.
- `CODE_SIGNING.md`, `PRIVACY.md`: политика подписи кода и политика конфиденциальности.
- `README.md`, `README.en.md`: описание проекта на русском и английском языках.
- `CHANGELOG.md`, `CHANGELOG.en.md`: список изменений для окна «Что нового».
- `docs/prompts/astra-6.3-logo.md` и `docs/prompts/astra-6.3-icons.md`: промты для генерации новых концептов логотипа и набора SVG-иконок.

## Участие

Смотрите [CONTRIBUTING.md](CONTRIBUTING.md). О проблемах безопасности сообщайте по правилам [SECURITY.md](SECURITY.md).

## Поддержать автора

Если RustLoad оказался полезным, автора можно поддержать на [DonationAlerts](https://www.donationalerts.com/r/ogzk). Эта же кнопка есть внизу окна приложения.

## Лицензия

Код распространяется по лицензии [MIT](LICENSE). Шрифты Onest и IBM Plex Mono распространяются по лицензии SIL Open Font License, тексты лицензий лежат в `assets\fonts\`.
