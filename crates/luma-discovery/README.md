# luma-discovery

Локальные рекомендации, сценарии Sense, миксы по времени и правила медиатеки для Luma 4.0.6. Библиотека принимает метаданные от хоста. Она не читает папки, не воспроизводит звук и не обращается к сети.

## Сборка

Выполните из корня репозитория.

~~~powershell
cargo fmt --manifest-path crates/luma-discovery/Cargo.toml -- --check
cargo test --manifest-path crates/luma-discovery/Cargo.toml --locked
cargo test --manifest-path crates/luma-discovery/Cargo.toml --locked --features js-parity -- --nocapture
cargo clippy --manifest-path crates/luma-discovery/Cargo.toml --locked --all-targets --all-features -- -D warnings
~~~

Проверка js-parity запускает Node.js с эталонными модулями версии 3.4 и синтетическими данными. Она сравнивает разбор запросов на русском и английском языках, сроки, отбор записей, перерасчёт миксов и правила медиатеки. Для обычной сборки и запуска плеера этот режим не нужен.

## Вызов из Rust

~~~rust
use luma_discovery::call;
use serde_json::json;

fn main() -> Result<(), String> {
let result = call("planSense", &[json!({
    "input": {"query":"Спокойный джаз для работы на 20 минут", "scene":"personal", "minutes":30, "liked":false},
    "settings":{"noRepeat":7,"privateMode":false,"rate":1,"fade":2},
    "files":[{"id":"local-a","file":"a","title":"Пример","artist":"Демо","genre":"Jazz","seconds":180,"bpm":92}],
    "journal":[], "likedIds":["local-a"], "analyses":{}, "seed":42
})])?;
assert_eq!(result["seconds"], 180);
Ok(())
}
~~~

Основной контракт имеет вид call(name: &str, args: &[Value]) -> Result<Value, String>. Имена команд совпадают с функциями в JS, функции на Rust экспортируются в snake_case. Для фоновых операций применяйте call_with_cancel(name, args, &AtomicBool) в пуле вычислений. При смене профиля или запроса выставьте флаг отмены и отбрасывайте ответы устаревшей операции. Не пишите в журнал пользовательские аргументы.

В JSON используйте массивы вместо Set и объекты с ключами вместо Map. Позиции аудио измеряются в секундах, метки now и at в миллисекундах Unix. Расчёт времени окончания использует системную часовую зону. Для воспроизводимости передайте now и seed. Источник случайных чисел повторяет алгоритм предпросмотра миксов версии 3.4. Для тестов random со значением от 0 включительно до 1 исключительно задаёт постоянный результат.

| Команда | Аргументы по порядку | Результат |
| --- | --- | --- |
| parseSense | input, settings, now | Сценарий, длительность, срок, темп, включённые и исключённые стили |
| planSense | Объект из примера | rows, points с объяснениями, seconds, spec, rejected, matches |
| scenes / initialSense | Без аргументов | Встроенные сценарии и исходные настройки |
| saveScenario / sensePresets | settings, name, input / settings | До 40 проверенных пресетов |
| rememberSense / restoreSense | settings, rows / settings, indexed, analyses | До 300 идентификаторов / rows, missing, seconds |
| filterMix | rows, options, analyses | rows и подсказка hint по ограничениям |
| buildMix | rows, filters, minutes, options | Фильтрация и подбор за один вызов. Возвращает rows, seconds, hint, genres и резерв pool только при options.nearest |
| timedMix | rows, minutes, генератор, options | rows и seconds. Объект с seed перемешивает, null сохраняет порядок |
| deadlineAt / replan | time, now / goal, queue, index, settings, analyses, elapsed, duration, now | Время окончания / очередь с неизменённой сыгранной частью |
| secondsLeft | rows, settings, analyses, elapsed, duration | Длительность с учётом скорости, обрезки и перехода |
| smart / fresh | rows, rule, quality / rows, history, days, now | Подходящие записи в исходном порядке |
| describe / discover | text / pages, history, days, now | Варианты запроса / объединение уже полученных результатов поиска |
| indexFiles / selectFiles | rows / index, rule | Индекс / выборка с учётом тегов и дубликатов |
| selectFileRows / filterTracks | rows, rule / rows, query, resolved | Выборка без передачи всего индекса / поиск по отображаемым полям |
| historyFinds | history, journal, favorites, mode, one, now | Повторные, забытые или длинные записи |
| artistReleases | artist, albums, seen, now | fresh и known. При работе через JSON добавьте fresh.id в seen перед следующим артистом |
| createDiscovery | input | Состояние и список запросов текущей страницы |
| discoveryMore | input, state, pages | Следующая страница с прежним порядком, исключениями и курсором |
| discoveryAudio | state или null, action | state, commands и флаг stale |
| wheelGesture | state или null, delta, now | state и шаг −1, 0 или 1 |

Остальные функции нормализации, метаданных, выбора версий и расчёта звука доступны в [диспетчере](src/lib.rs).

Для нативного окна `SmartFilter::new(&rule, &formats)` компилирует условие один раз и проверяет записи по одной через `matches`. Интерфейс хранит только позиции совпадений. `create_discovery_from` заимствует массивы файлов, чарта и журнала без копирования, а `discovery_page` принимает ограничение на количество локальных записей за шаг. Пустая промежуточная страница с `complete: false` требует продолжения с возвращённого курсора.

## Лента рекомендаций

1. Передайте createDiscovery объект с полями files, seeds, chart, account, journal, noRepeat, options, privateMode и при необходимости now, seed. В options задаются source со значением files, catalog или all, ограничение minutes и массив hidden.
2. Выполните только команды из state.requests. Возвращаются только similar или wave с публичным ID каталога. Локальный ключ, путь и название файла в запрос не попадают. Если requests пуст, передайте пустой массив ответов.
3. Передайте discoveryMore исходный объект, предыдущее состояние и массив ответов в исходном порядке. Один ответ представляет массив треков. Не заменяйте отсутствующую страницу пустым ответом при сетевой ошибке. Повторите исходный запрос либо закройте подборку.
4. Ограничения на сессию составляют четыре исходных трека, 240 карточек и 100 скрытых записей. Для больших медиатек используйте напрямую Discovery, который заимствует исходную библиотеку. Методы begin, cancel и submit защищают от одновременного применения двух страниц.

Состояние предпросмотра Preview выдаёт команды хосту. По действию play передайте track, analyses, quality, full и now. Возвращайте события ready, playing, waiting, time с currentTime, ended и error с исходным generation. Устаревший ответ помечается stale. Передача tick при достижении deadline завершит зависшее ожидание через 15 секунд. Команды stop и pause освобождают или приостанавливают источник. В состоянии нет сетевых ссылок и путей к файлам.

В приватном режиме Sense исключает журнал из ранжирования и отключает сохранение сценариев и последнего микса. Восстановление требует действительных локальных ключей. Текст запроса остаётся на устройстве.

Для больших медиатек используйте `SenseScan::begin(request, journal, stop)`. Передавайте полный заимствованный срез и карту измерений в `advance(files, analyses, 256, 2, stop)` до получения `Some(plan)`. Подбор хранит только позиции и оценки кандидатов. При смене профиля, ревизии медиатеки или параметров удалите объект подбора. Размер шага не меняет результат для того же seed.
