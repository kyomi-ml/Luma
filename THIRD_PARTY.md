# Сторонние компоненты

[Сборка](docs/BUILD.md) · [Исходники](README.md)

При упаковке [package-windows.mjs](scripts/package-windows.mjs) собирает уведомления библиотек JavaScript и Rust, профилей наушников и нативных компонентов в `THIRD-PARTY-NOTICES.txt`. Файл входит в установочную сборку MSI. Закреплённые версии зависимостей приведены в [package-lock.json](package-lock.json), [Cargo.lock оболочки](src-tauri/Cargo.lock) и [Cargo.lock аудиовыхода](native/Cargo.lock).

| Компонент | Источник и условия |
| --- | --- |
| Liquid Glass | [bilalgursen/liquid-glass](https://github.com/bilalgursen/liquid-glass), [лицензия MIT](src/components/liquid-glass/LICENSE). Компоненты адаптированы для настольного интерфейса |
| Звуковые эффекты в архивном видео | [Уведомление Rustify](public/LICENSE.rustify.txt) |
| AutoEq | [Профили устройств](https://github.com/jaakkopasanen/AutoEq), [лицензия](licenses/AutoEq-LICENSE.txt). Источники измерений указаны в данных профилей |
| Node.js | [Лицензии](licenses/Node-LICENSE.txt) |
| Microsoft WebView2 и компоненты Visual C++ | Компоненты Windows, для которых действуют условия Microsoft. Источники и проверка архивов приведены в [скрипте упаковки](scripts/portable.py) |

Яндекс и Discord — сторонние сервисы. Права на записи, обложки и тексты принадлежат их правообладателям. В релизе отсутствует музыкальный каталог. Снимки интерфейса и ролик используют демонстрационные данные.

Собственный код Luma с версии 1.0.1 распространяется по [GNU GPL версии 3](LICENSE) (GPL-3.0-only). Для компонентов под Apache 2.0 прилагается [полный текст лицензии](licenses/Apache-2.txt). Сторонние компоненты, шрифты и ресурсы сохраняют свои лицензии. Условия их распространения приведены выше и в файле уведомлений сборки.
