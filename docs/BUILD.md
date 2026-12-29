# Сборка Luma 4.0.0 для Windows x64

[Скачать MSI](https://github.com/kyomi-ml/Luma/releases/download/v4.0.0/Luma-4.0.0-x64.msi) · [Исходники 4.0.0](https://github.com/kyomi-ml/Luma/archive/refs/tags/v4.0.0.zip) · [Установка и восстановление](../installer/README.md)

## 1. Подготовьте рабочую папку

Распакуйте исходники в отдельную папку и откройте PowerShell 7 в её корне, рядом с `package.json`. Для запуска плеера установите Microsoft WebView2 Runtime.

| Инструмент | Для чего нужен |
| --- | --- |
| Visual Studio Build Tools с компонентами «Разработка классических приложений на C++», MSVC x64 и Windows SDK | Компоновка нативных компонентов и сборка SQLite |
| Rust stable с целевой платформой `x86_64-pc-windows-msvc` и поддержкой edition 2024 | Windows-оболочка Tauri, аудиовыход и загрузчик |
| Node.js 24 x64 с npm | Режим совместимости, тесты, упаковка и сборочные данные каталога Яндекса |
| Python 3.10+ с командой `python` | Упаковка исполняемого файла стандартной библиотекой |
| .NET SDK 8 или новее | Сборка мастера WiX, проверка кабинета MSI |

В контрольном окружении использованы Node.js 24.22.0, npm 11.19.1, rustc и Cargo 1.97.1, Python 3.10.0. Перед сборкой проверьте, какие инструменты видит терминал.

```powershell
node --version
npm.cmd --version
rustc -Vv
cargo -V
python --version
```

## 2. Соберите и проверьте пакет

```powershell
npm.cmd ci --ignore-scripts
pwsh -NoProfile -File ./scripts/build.ps1
if ($LASTEXITCODE) { throw 'Ошибка сборки' }
Get-FileHash -LiteralPath './release/Luma-4.0.0-x64.msi' -Algorithm SHA256
```

Команда `npm.cmd run package:msi` запускает тот же сценарий. Он выполняет тесты, собирает нативный интерфейс, звуковой движок, службы Rust и интерфейс совместимости, проверяет комплект и упаковывает его вместе с интерфейсом WiX. При первой сборке нужен доступ к реестрам npm и Cargo, пакету VC143 CRT Microsoft и WiX. Скрипты сверяют контрольные суммы загруженных компонентов.

- В выпуск входит один установщик `release/Luma-4.0.0-x64.msi`. Для распространения подготовьте SHA256SUMS.txt и проверьте скачанный пакет.
- `npm.cmd run package:payload` оставляет промежуточный `release/noctlume-4.0.0-Portable.exe` для WiX и локальных тестов. При сборке MSI скрипт повторно извлекает вложенный файл и сверяет его SHA-256. В Windows он устанавливается как `noctlume.exe`.
- Для проверок сборщика выполните `python -B scripts/check-packaging.py` и `node scripts/check-release-source.mjs`. Установку и удаление проверяйте на отдельном образе Windows по [методике тестирования](TESTING.md).

## 3. Повторная сборка

Все десять [компонентов Rust](../crates/) имеют собственные Cargo.lock. Устанавливайте зависимости npm перед Cargo. При компиляции каталог читает параметры совместимости из зафиксированной версии SDK. Для обычного воспроизведения Node.js не устанавливается. После сборки веб-ресурсов запустите в корне проекта команду <code>pwsh -NoProfile -File scripts/check-native.ps1 -Upgrade</code>. Она проверит нативное окно на изолированном рабочем столе и перенесёт тестовый фон через WebView2. Если WebView2 отсутствует, опустите <code>-Upgrade</code>.

Сохраняйте [package-lock.json](../package-lock.json), [native/Cargo.lock](../native/Cargo.lock) и [src-tauri/Cargo.lock](../src-tauri/Cargo.lock). Для работы без сети заранее подготовьте зависимости npm, кэш Cargo, проверенный архив `.cache/crt.vsix` и компоненты WiX. Время упаковки, компилятор, метаданные ZIP и идентификаторы MSI могут менять SHA-256. Проверяйте получившуюся сборку независимо.

## Видеообзор Luma 3.2.2

Выпуск 4.0.0 сохраняет [ролик 3.2.2](https://github.com/kyomi-ml/Luma/releases/download/v3.2.2/preview.mp4) и снимки той же версии. Для сборки MSI переснимать их не нужно. Чтобы воспроизвести съёмку, используйте исходники тега `v3.2.2`.

Выполните из корня проекта в Windows с Chrome и зависимостями npm. Укажите путь к FFmpeg в переменной среды `FFMPEG` или установите Python с `imageio-ffmpeg`.

```powershell
npm.cmd run build
# Необязательно. Укажите свой оригинальный WAV длиной 30 секунд.
$env:NOCTLUME_SCORE = 'C:\Audio\original.wav'
node scripts/preview-v3.mjs
```

Без WAV в ролике останутся эффекты. Команды `--capture`, `--board`, `--render`, `--gif`, `--finish` позволяют повторить отдельные этапы. Для съёмки используется интерфейс плеера с демонстрационной медиатекой и тестовым мостом Tauri. Сначала проверьте `.cache/aaa-video/board.jpg`, затем видео целиком со звуком. Перенесите одобренные `preview.mp4`, `preview.gif` и `shots/home.jpg` в `docs/media`, последний под именем `home-322.jpg`. Для обложки обзора подготовьте снимок «Винил» в PNG размером 1330 × 875 под именем `docs/media/vinyl-322.png`. Оригинал звуковой дорожки храните отдельно. Проверьте воспроизведение командой `node scripts/check-site.mjs`.
