import { uiLocale } from './uiText.mjs'

// Imported titles, artists and filenames are user data. Only translate labels.
const labels = {
  fromApps: ['Из других приложений', 'From other apps'],
  transfer: ['Перенос плейлиста', 'Transfer a playlist'],
  inputMode: ['Способ переноса', 'Transfer method'],
  file: ['Файл', 'File'],
  paste: ['Вставить текст', 'Paste text'],
  link: ['Ссылка', 'Link'],
  linkLabel: ['Публичная ссылка на плейлист Яндекс Музыки', 'Public Yandex Music playlist link'],
  linkHint: [
    'Подойдёт ссылка с числовыми номерами пользователя и плейлиста. Перед запросом уберём параметры ссылки.',
    'Use a link with numeric user and playlist IDs. Query parameters will be removed.',
  ],
  linkNotice: [
    'По кнопке ниже Яндекс Музыка получит только номера пользователя и плейлиста.',
    'The button below sends only the user and playlist IDs to Yandex Music.',
  ],
  linkFallback: [
    'Для ссылок с логином, UUID или из другого сервиса выберите файл или вставьте названия треков.',
    'For a username, UUID or another service, choose a file or paste track titles.',
  ],
  linkLogin: [
    'Для открытия ссылки подключите Яндекс Музыку. Файлы и текст доступны без входа.',
    'Connect Yandex Music to open a link. Files and text work without signing in.',
  ],
  loadLink: ['Запросить плейлист', 'Request playlist'],
  viewLink: ['Проверить ссылку', 'Review link'],
  fetching: ['Получаем плейлист…', 'Getting playlist…'],
  LINK_UNAVAILABLE: [
    'Яндекс Музыка не вернула доступных записей. Проверьте ссылку и доступ или выберите выгрузку.',
    'Yandex Music returned no accessible tracks. Check the link and access, or use an exported file.',
  ],
  inputNote: [
    'Сначала поищем треки в вашей медиатеке. Перед сохранением вы сможете проверить каждую строку.',
    'We’ll look in your library first. Review each match before saving.',
  ],
  choose: ['Выбрать файл', 'Choose file'],
  fileTypes: [
    'CSV, TSV, TXT, JSON, XML, PLS, WPL, M3U и M3U8',
    'CSV, TSV, TXT, JSON, XML, PLS, WPL, M3U and M3U8',
  ],
  limits: ['До 8 МиБ и 50 000 строк', 'Up to 8 MiB and 50,000 rows'],
  rawText: ['Список треков', 'Track list'],
  example: ['Исполнитель — Название\nИсполнитель — Другой трек', 'Artist — Title\nArtist — Another track'],
  pasteHint: [
    'Один трек в строке. Можно вставить столбцы из таблицы.',
    'One track per line. You can paste columns from a spreadsheet.',
  ],
  help: ['Как подготовить список', 'How to prepare your list'],
  service: ['Исходное приложение', 'Source app'],
  spotify: [
    'Выберите экспорт плейлиста в JSON или CSV с названиями треков и исполнителями.',
    'Choose an exported JSON or CSV playlist with track titles and artists.',
  ],
  apple: [
    'Используйте XML медиатеки iTunes или текстовый экспорт плейлиста с колонками названия и исполнителя.',
    'Use iTunes library XML or a text playlist export with title and artist columns.',
  ],
  youtube: [
    'Подойдёт CSV из Google Takeout. Если в нём только ID видео, потребуется найти записи вручную.',
    'Use a Google Takeout CSV. If it only contains video IDs, match those tracks manually.',
  ],
  vk: [
    'Выберите сохранённый список в CSV или JSON с исполнителями и названиями либо вставьте текст.',
    'Choose an exported CSV or JSON with artists and titles, or paste a track list.',
  ],
  yandex: [
    'Вставьте строки с исполнителями и названиями либо выберите ранее сохранённый список в CSV или JSON.',
    'Paste artist and title pairs, or choose a saved CSV or JSON list.',
  ],
  soundcloud: [
    'Выберите выгрузку с названиями и авторами или вставьте текст. Одной ссылки для поиска недостаточно.',
    'Use an export with track titles and artists, or paste text. Links alone cannot identify matches.',
  ],
  others: ['Другие приложения', 'Other apps'],
  generic: [
    'Вставьте список «Исполнитель — Название» или таблицу CSV с колонками Artist и Title.',
    'Paste an Artist — Title list or use a CSV file with Artist and Title columns.',
  ],
  preview: ['Проверить список', 'Review list'],
  newList: ['Новый плейлист', 'New playlist'],
  chooseList: ['Плейлист в файле', 'Playlist in file'],
  listNumber: ['Номер плейлиста', 'Playlist number'],
  listName: ['Название нового плейлиста', 'New playlist name'],
  existingName: ['Сохранённый плейлист', 'Saved playlist'],
  cancel: ['Отмена', 'Cancel'],
  back: ['Назад', 'Back'],
  changeSource: ['Другой список', 'Change list'],
  opening: ['Читаем список…', 'Reading list…'],
  indexing: ['Проверяем медиатеку…', 'Checking library…'],
  matching: ['Сопоставляем записи…', 'Matching tracks…'],
  searching: ['Ищем в Яндекс Музыке…', 'Searching Yandex Music…'],
  saving: ['Сохраняем плейлист…', 'Saving playlist…'],
  count: ['{0} из {1}', '{0} of {1}'],
  heading: ['Совпадения', 'Matches'],
  filter: ['Показать строки', 'Show rows'],
  all: ['Все', 'All'],
  pending: ['Пропуски', 'Gaps'],
  savedRow: ['Уже в плейлисте', 'Already in the playlist'],
  explicit: ['Без цензуры', 'Explicit'],
  clean: ['С цензурой', 'Clean'],
  live: ['Концертная запись', 'Live'],
  studio: ['Студийная запись', 'Studio'],
  editionConflict: ['Противоречивые пометки', 'Conflicting edition labels'],
  ready: ['Готово', 'Matched'],
  review: ['На выбор', 'Review'],
  missing: ['Не найдены', 'Missing'],
  skip: ['Исключены', 'Excluded'],
  idOnly: ['Только ссылка или ID', 'Link or ID only'],
  idHint: [
    'В выгрузке нет названия. Ссылки не открываем. Введите исполнителя или трек, чтобы выбрать запись вручную.',
    'No title was included. Links stay closed. Enter an artist or title to choose a track manually.',
  ],
  lookupFailed: ['Ошибка поиска', 'Search failed'],
  noHit: ['Нет совпадения', 'No match'],
  pickMatch: ['Выбрать запись', 'Choose a track'],
  chooseManually: ['Найти вручную', 'Find manually'],
  omit: ['Не добавлять', 'Exclude row'],
  restore: ['Вернуть строку', 'Restore row'],
  excluded: ['Исключено', 'Excluded'],
  emptyFilter: ['Нет таких строк', 'No rows in this group'],
  local: ['На устройстве', 'On device'],
  library: ['Медиатека', 'Library'],
  catalog: ['Яндекс Музыка', 'Yandex Music'],
  search: ['Поиск в медиатеке', 'Search library'],
  searchHint: ['Исполнитель или название', 'Artist or title'],
  searchResults: ['Варианты для строки {0}', 'Matches for row {0}'],
  manualHint: [
    'Введите название или исполнителя, чтобы найти другой вариант.',
    'Enter a title or artist to look for another match.',
  ],
  previous: ['Предыдущие строки', 'Previous rows'],
  next: ['Следующие строки', 'Next rows'],
  page: ['Страница', 'Page'],
  sourceRow: ['Строка {0}', 'Row {0}'],
  copy: ['Список пропусков', 'Unmatched list'],
  copyHint: [
    'Выделите нужные строки и нажмите Ctrl+C. Номера соответствуют исходному списку.',
    'Select the rows you need and press Ctrl+C. Numbers follow the original list.',
  ],
  noText: ['Найти вручную по исходному списку', 'Check the original list manually'],
  unsaved: ['Пропущено при чтении · {0}', 'Skipped while reading · {0}'],
  willSave: [
    'Новый личный плейлист · {0} из {1}. Сохраним порядок и повторы.',
    'The new private playlist will include {0} of {1}. Order and duplicates are preserved.',
  ],
  noSelection: ['Выберите хотя бы одну запись для сохранения.', 'Choose at least one track to save.'],
  save: ['Создать плейлист', 'Create playlist'],
  resume: ['Дополнить плейлист', 'Complete playlist'],
  chooseAction: ['Выбрать действие', 'Choose action'],
  fillGaps: ['Добавить треки', 'Add tracks'],
  resumeCount: ['Уже сохранено · {0}. Добавим · {1}.', 'Already saved · {0}. To add · {1}.'],
  resumeQuestion: [
    'Добавить найденные треки на исходные места? Сохранённые записи и повторы останутся в плейлисте.',
    'Add the new matches in their original positions? Saved tracks and repeats will stay in the playlist.',
  ],
  resumeShared: [
    'Изменения увидят другие профили на этом компьютере.',
    'Other profiles on this computer will see these changes.',
  ],
  noNewMatches: [
    'Новых совпадений пока нет. Можно вернуться к списку и выбрать записи вручную.',
    'No new matches yet. Go back to the list to select tracks manually.',
  ],
  completed: [
    'Все выбранные треки уже в плейлисте. Исключённые строки можно вернуть при проверке списка.',
    'All selected tracks are already in the playlist. You can restore excluded rows in the review.',
  ],
  legacyQuestion: [
    'Нашли одноимённый плейлист с теми же треками по порядку. Добавить в него недостающие записи?',
    'A playlist with the same name contains these tracks in order. Add the missing tracks to it?',
  ],
  possiblePartial: [
    'В профиле уже есть плейлист с таким названием и частью этих треков. Сохраним его без изменений.',
    'A playlist with the same name already contains some of these tracks. It will stay unchanged.',
  ],
  progressConflict: [
    'Состав плейлиста изменился. Чтобы сохранить ваши правки, найденные треки можно сохранить отдельной копией.',
    'The playlist has changed. You can save the matches as a separate copy to keep your edits.',
  ],
  changedDuringSave: [
    'Плейлист изменился после проверки. Откройте список заново, чтобы увидеть изменения.',
    'The playlist changed after the review. Reopen the list to see the changes.',
  ],
  copyCount: ['Треков в копии · {0}', 'Tracks in copy · {0}'],
  alreadyHere: [
    'В профиле уже есть плейлист с таким названием и теми же треками в том же порядке.',
    'This profile already has a playlist with the same name and the same tracks in the same order.',
  ],
  trackCount: ['Треков · {0}', 'Tracks · {0}'],
  makeCopy: ['Создать копию', 'Create a copy'],
  keep: ['Оставить как есть', 'Keep existing'],
  changedFiles: [
    'Состав медиатеки изменился. Закройте окно и повторите импорт.',
    'Your library has changed. Close this dialog and import again.',
  ],
  added: ['Добавлено в «{0}» · {1}', 'Added to “{0}” · {1}'],
  online: ['Искать в Яндексе', 'Search Yandex'],
  nextBatch: ['Искать следующие', 'Search next batch'],
  retry: ['Повторить пропуски', 'Retry unmatched'],
  localOnly: [
    'Поиск по медиатеке. Для поиска в Яндексе подключите аккаунт Яндекс Музыки.',
    'Searching your library. Connect a Yandex Music account to search its catalog.',
  ],
  onlineHint: [
    'Без вашего подтверждения запросы останутся на этом устройстве.',
    'Queries stay on this device until you confirm.',
  ],
  consent: ['Поиск в Яндекс Музыке', 'Search Yandex Music'],
  submit: ['Отправить запросы', 'Send queries'],
  sendNote: [
    'В Яндекс Музыку отправятся только указанные ниже поисковые фразы. Файл, пути, ссылки и ID останутся на устройстве.',
    'Only the search terms below will be sent to Yandex Music. Your file, paths, links and IDs stay on this device.',
  ],
  batch: [
    'Запросов · {0}. За один раз до 20, не чаще одного в секунду.',
    '{0} queries. Up to 20 per batch, at most one per second.',
  ],
  stopNote: [
    'Отмена остановит следующие запросы. Готовые совпадения сохранятся в предпросмотре.',
    'Cancel stops further queries. Completed matches stay in the preview.',
  ],
  blockedQuery: [
    'Для поиска в Яндексе введите название без ссылок, путей и ID.',
    'Enter a title without links, paths or IDs to search Yandex.',
  ],
  result: ['Добавлено совпадений · {0}. Ошибок поиска · {1}.', 'New matches · {0}. Search errors · {1}.'],
  cancelled: [
    'Поиск остановлен. Уже найденные записи остались в списке.',
    'Search stopped. Completed matches are still in the list.',
  ],
  failed: [
    'Не удалось выполнить поиск. Проверьте подключение и повторите.',
    'Could not search. Check your connection and try again.',
  ],
  saveFailed: [
    'Не удалось сохранить изменения. Проверьте свободное место и повторите.',
    'Could not save your changes. Check free disk space and try again.',
  ],
  portable: ['без путей', 'without paths'],
  exportNote: [
    'Сохранятся название плейлиста, треки, исполнители, альбомы и длительность. Без аудио, ссылок, путей и ключей файлов.',
    'Includes playlist name, track titles, artists, albums and duration. No audio, links, paths or file keys.',
  ],
  preparing: ['Готовим файл…', 'Preparing file…'],
  exportReport: ['Готово к экспорту · {0} из {1} · {2} КиБ', 'Ready to export · {0} of {1} · {2} KiB'],
  exportSkipped: ['Без подходящего названия · {0}', 'Without a usable title · {0}'],
  EXPORT_EMPTY: [
    'Нет записей с подходящими названиями. Проверьте теги или выберите другой плейлист.',
    'No usable track titles. Check the tags or choose another playlist.',
  ],
  IMPORT_TOO_LARGE: [
    'Файл больше 8 МиБ. Разделите его на несколько списков.',
    'File exceeds 8 MiB. Split it into smaller lists.',
  ],
  IMPORT_TOO_MANY_ROWS: [
    'В списке больше 50 000 строк. Разделите его на несколько частей.',
    'There are more than 50,000 rows. Split the list into smaller parts.',
  ],
  IMPORT_ENCODING: [
    'Не удалось прочитать кодировку. Сохраните файл в UTF-8.',
    'Cannot read this encoding. Save the file as UTF-8.',
  ],
  IMPORT_INVALID: [
    'Не удалось прочитать список. Проверьте формат или вставьте текст.',
    'Could not read the list. Check the format or paste text.',
  ],
  IMPORT_UNSUPPORTED: [
    'Формат не поддерживается. Выберите другой файл или вставьте текст.',
    'Unsupported format. Choose another file or paste text.',
  ],
  IMPORT_EMPTY: [
    'В списке нет треков. Выберите другой список.',
    'No tracks in this list. Choose another list.',
  ],
  IMPORT_UNSAFE_XML: [
    'XML содержит небезопасные элементы. Используйте обычный экспорт плейлиста.',
    'Unsafe XML elements detected. Use a standard playlist export.',
  ],
  IMPORT_INDEX: ['Не удалось найти выбранный список в файле.', 'Selected playlist was not found in this file.'],
}

export function transferText(key, ...values) {
  const en = uiLocale() === 'en-US'
  const value = (labels[key] || labels.IMPORT_INVALID)[en ? 1 : 0]
  return value.replace(/\{(\d+)\}/g, (_, i) =>
    typeof values[i] === 'number' ? values[i].toLocaleString(uiLocale()) : values[i],
  )
}
