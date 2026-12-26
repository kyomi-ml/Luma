# Сторонние компоненты

[Сборка](docs/BUILD.md) · [Исходники](README.md)

При упаковке [package-windows.mjs](scripts/package-windows.mjs) собирает уведомления библиотек JavaScript и Rust, моделей и нативных компонентов в `THIRD-PARTY-NOTICES.txt`. Файл входит в поставку Portable. Закреплённые версии зависимостей приведены в [package-lock.json](package-lock.json), [Cargo.lock оболочки](src-tauri/Cargo.lock) и [Cargo.lock аудиовыхода](native/Cargo.lock).

| Компонент | Источник и условия |
| --- | --- |
| Liquid Glass | [bilalgursen/liquid-glass](https://github.com/bilalgursen/liquid-glass), [лицензия MIT](src/components/liquid-glass/LICENSE). Компоненты адаптированы для настольного интерфейса |
| Звуки интерфейса | [Уведомление Rustify](public/LICENSE.rustify.txt) |
| AutoEq | [Профили устройств](https://github.com/jaakkopasanen/AutoEq), [лицензия](models/AutoEq-LICENSE.txt). Источники измерений указаны в данных профилей |
| HTDemucs | [Лицензия](models/Demucs-LICENSE.txt). Экспорт ONNX StemSplitio, ревизия `d54ed9e` |
| OPUS-MT EN→RU | Helsinki-NLP, квантованная версия Xenova, ревизия `e050376`. [Apache 2.0](models/Apache-2.txt) |
| ONNX Runtime | [Уведомления](models/ORT-NOTICES.txt) |
| Node.js | [Лицензии](models/Node-LICENSE.txt) |
| Microsoft WebView2 и компоненты Visual C++ | Компоненты Windows, для которых действуют условия Microsoft. Источники и проверка архивов приведены в [скрипте упаковки](scripts/portable.py) |

Яндекс и Discord — сторонние сервисы. Права на записи, обложки и тексты принадлежат их правообладателям. В релизе отсутствует музыкальный каталог. Снимки интерфейса и ролик используют демонстрационные данные.

Собственный код noctlume с версии 1.0.1 распространяется по [GNU GPL версии 3](LICENSE) (GPL-3.0-only). Сторонние компоненты, модели, шрифты и ресурсы сохраняют свои лицензии. Условия их распространения приведены выше и в файле уведомлений сборки.
