# Luma с локальным манифестом WinGet

Для версии **3.3.1** используйте [установщик MSI](README.md) или сгенерируйте локальный манифест из проверенного MSI по инструкции ниже. [Архив манифестов 3.0.0](https://github.com/kyomi-ml/Luma/releases/download/v3.0.0/noctlume-3.0.0-winget.zip) и его [контрольная сумма](https://github.com/kyomi-ml/Luma/releases/download/v3.0.0/SHA256SUMS.txt) относятся только к 3.0.0.

[English](WINGET.en.md) · [MSI и восстановление](README.md) · [Выпуски на GitHub](https://github.com/kyomi-ml/Luma/releases)

Этот вариант предназначен для Windows x64. Установка действует для текущего пользователя. Идентификатор `kyomi-ml.noctlume` принадлежит локальному манифесту. Создание этих файлов ничего не публикует в каталоге Microsoft.

В Luma 3.2.2, 3.2.3 и 3.3.0 доступно встроенное обновление через **Настройки → Хранилище → Проверить обновления**. Для установки или перехода с noctlume скачайте `Luma-3.3.1-x64.msi` и запустите его под той же учётной записью Windows. Старые версии noctlume не могут получить этот выпуск через встроенное обновление после смены имени репозитория. Для запуска плеера требуется Microsoft Edge WebView2 Runtime. Валидация WinGet не подтверждает наличие этой внешней зависимости. Перед обновлением создайте резервную копию профиля и закройте плеер, включая значок в трее.

## Проверить три готовых файла

Если у вас уже есть набор YAML, положите в отдельный каталог три файла одной версии. Они описывают версию, установщик и русскую локализацию пакета. В PowerShell укажите путь к этому каталогу и проверьте его.

```powershell
$Manifest = (Resolve-Path -LiteralPath './manifest').Path
winget validate --manifest $Manifest --disable-interactivity
if ($LASTEXITCODE) { throw 'Manifest validation failed.' }
```

[Проверка WinGet](https://learn.microsoft.com/en-us/windows/package-manager/winget/validate) проверяет структуру описания. Отдельно сверьте `InstallerUrl` с адресом MSI в официальном выпуске, а `InstallerSha256` с записью для этого MSI в `SHA256SUMS.txt`. Установщик не подписан издателем. Контрольная сумма позволяет проверить соответствие файла выпуску.

## Сгенерировать набор из MSI

Нужны PowerShell 7, установленный WinGet и исходники с [генератором](../scripts/build-winget.ps1). В корне проекта положите скачанный MSI с исходным именем в папку `release`. В примере используется MSI 3.3.1. Замените значение `$Version` на точную версию своего MSI. Скрипт читает свойства Windows Installer без запуска установки. Следующая команда получает с GitHub только таблицу контрольных сумм.

```powershell
$Version = '3.3.1'
$Asset = "Luma-$Version-x64.msi"
$Base = "https://github.com/kyomi-ml/Luma/releases/download/v$Version"
$Sums = (Invoke-WebRequest -Uri "$Base/SHA256SUMS.txt" -TimeoutSec 30).Content
if ($Sums -is [byte[]]) { $Sums = [Text.Encoding]::UTF8.GetString($Sums) }
$Pattern = '^([A-Fa-f0-9]{64})\s+' + [regex]::Escape($Asset) + '$'
$Rows = @($Sums -split '\r?\n' | Where-Object { $_ -cmatch $Pattern })
if ($Rows.Count -ne 1) { throw 'Expected one checksum for the selected MSI.' }
$Hash = ($Rows[0] -split '\s+')[0]
$Set = & ./scripts/build-winget.ps1 -Version $Version -ExpectedSha256 $Hash
$Manifest = $Set.ManifestDirectory
winget validate --manifest $Manifest --disable-interactivity
if ($LASTEXITCODE) { throw 'Manifest validation failed.' }
```

Указать другую папку с установщиком можно параметром `-MsiPath`, а корень вывода задаёт `-OutputRoot`. Генератор может работать без сети с заранее проверенным SHA-256. По умолчанию результат записывается в `release/winget/manifests/k/kyomi-ml/noctlume/<версия>/`. Перезапуск с теми же данными оставляет файлы без изменений. Если каталог содержит другую версию описания или дополнительные файлы, выберите новый корень вывода.

## Установка и обновление

[Установка из локального манифеста](https://learn.microsoft.com/en-us/windows/package-manager/winget/install) возможна, если её разрешил администратор компьютера. Скрипты проекта оставляют настройки WinGet без изменений. Когда такая установка запрещена, используйте MSI напрямую. Набор манифестов ссылается на GitHub, поэтому WinGet скачает MSI, даже если локальная копия уже была проверена.

Для первой установки выполните

```powershell
winget install --manifest $Manifest --scope user --interactive
```

Для [обновления](https://learn.microsoft.com/en-us/windows/package-manager/winget/upgrade) получите проверенный набор следующей версии и укажите в `$Manifest` путь к нему. Если WinGet не распознал прежнюю установку, запустите новый MSI из GitHub под тем же пользователем Windows. Для перехода с прежних Setup и Portable см. [инструкцию по установке](README.md).

```powershell
winget upgrade --manifest $Manifest --interactive
```

Откройте **Luma** через выбранный ярлык. Без ярлыков нажмите **Win + R** и введите `%LOCALAPPDATA%\Programs\noctlume MSI\noctlume.exe`. Проверьте номер версии, профиль и библиотеку. Для удаления откройте **Параметры → Приложения → Установленные приложения → Luma**. Удаление плеера сохраняет личные файлы и профиль.

## Проверка при подготовке выпуска

Из корня проекта после выбора `$Version` и проверки `$Hash` выполните

```powershell
pwsh -NoProfile -File ./scripts/check-winget.ps1 -Version $Version -ExpectedSha256 $Hash
```

Проверяются версия, архитектура, производитель, семейство установки, размер набора, адрес, контрольная сумма, повторная генерация и отказ от перезаписи чужого набора. Последний шаг запускает WinGet для трёх файлов. Полный цикл MSI с установкой, обновлением и удалением проверяется отдельно на одноразовой Windows. [Описание формата манифеста](https://learn.microsoft.com/en-us/windows/package-manager/package/manifest).
