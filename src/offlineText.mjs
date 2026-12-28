import { uiLocale } from './uiText.mjs'

const labels = {
  upload: ['Сохранить в Яндекс Музыке', 'Save to Yandex Music'],
  yandexFiles: ['Мои файлы в Яндекс Музыке', 'My files in Yandex Music'],
  yandexAuto: ['Автоматически загружать мои записи', 'Automatically upload my recordings'],
  yandexDestination: [
    'Ваши записи из «Моих файлов», включая новые, отправятся в приватный плейлист «noctlume · Мои файлы». Оригиналы останутся на компьютере.',
    'Your current and future recordings in My files go directly to the private “noctlume · Мои файлы” playlist. Originals stay on your computer.',
  ],
  legacyCloud: [
    'Здесь остались ранее загруженные файлы, обмен плейлистами и очередью. Новые аудиофайлы хранятся в Яндекс Музыке.',
    'Previously uploaded files, playlist and queue sync remain here. New audio uploads go to Yandex Music.',
  ],
  uploadPaused: ['В приватном режиме и без сети загрузка приостановлена.', 'Uploads pause in private mode and offline.'],
  checkYandex: [
    'Перед повтором проверьте плейлист в Яндекс Музыке. Если ответ потерялся, повторная отправка может создать копию.',
    'Check your playlist in Yandex Music before retrying. An interrupted response may lead to duplicate uploads.',
  ],
  examining: ['Проверяем доступность…', 'Checking availability…'],
  catalog: ['Записи в каталоге', 'Catalog tracks'],
  files: ['Мои файлы', 'My files'],
  external: ['Внешний источник или подмена', 'External source or alternate recording'],
  invalid: ['Нет номера трека или альбома', 'Missing track or album ID'],
  unavailable: ['Нет доступа к записи', 'Unavailable recording'],
  owner: ['Файл другого профиля', 'File owned by another profile'],
  missing: ['Файл не найден', 'File not found'],
  format: ['Неподдерживаемый формат или размер', 'Unsupported format or size'],
  kept: ['Останутся только здесь', 'Will stay here'],
  include: ['Загрузить мои файлы в Яндекс Музыку', 'Upload my files to Yandex Music'],
  excluded: [
    'Файлы без разрешения и аудио из сторонних сервисов не отправляются.',
    'Other profiles’ files and audio from third-party services are excluded.',
  ],
  rights: [
    'Включайте загрузку, только если у вас есть права на эти записи.',
    'Only upload recordings you have the right to upload.',
  ],
  summary: ['Приватный плейлист «{0}» · {1} из {2}', 'Private playlist “{0}” · {1} of {2}'],
  create: ['Создать плейлист', 'Create playlist'],
  created: ['Добавлено · {0}. Пропущено · {1}.', 'Added · {0}. Skipped · {1}.'],
  reportError: [
    'Не удалось проверить записи. Проверьте подключение и профиль.',
    'Could not check these tracks. Check the connection and active profile.',
  ],
  retry: ['Повторить', 'Retry'],
  cancel: ['Отмена', 'Cancel'],
  back: ['Назад', 'Back'],
  close: ['Готово', 'Done'],
  recoverList: ['Восстановить один плейлист', 'Restore one playlist'],
  listCount: ['Записей в копии · {0}', 'Tracks in backup · {0}'],
  listEmpty: [
    'Пустой плейлист нельзя восстановить поверх другого.',
    'An empty playlist cannot replace another playlist.',
  ],
  listTitle: ['Без названия', 'Untitled'],
  chooseCopy: [
    'Выберите плейлист из копии. Остальные списки и очередь сохранятся.',
    'Choose a playlist from this backup. Other playlists and the queue will stay intact.',
  ],
  confirmCopy: [
    'Сначала сохраним текущее состояние. Вернём этот плейлист из копии и закроем общий доступ к нему. Остальные списки, очередь, файлы и настройки останутся на месте.',
    'We’ll first back up the current state, then restore this playlist and turn off sharing for it. Other playlists, the queue, files and preferences will stay intact.',
  ],
  copyNone: ['В копии нет доступных плейлистов.', 'There are no available playlists in this backup.'],
  next: ['Дальше', 'Next'],
  previous: ['Назад', 'Previous'],
  copyFailed: [
    'Не удалось проверить плейлист. Выберите другую копию.',
    'Could not verify the playlist. Choose another backup.',
  ],
  storage: ['Кэш и офлайн-копии', 'Cache and offline copies'],
  manage: ['Управлять', 'Manage'],
  usage: ['Занято · {0}', 'In use · {0}'],
  space: ['Можно освободить · {0}', 'Available to free · {0}'],
  catalogCache: ['Кэш версий', 'Version cache'],
  covers: ['Обложки · {0}', 'Covers · {0}'],
  temporary: ['Временные файлы', 'Temporary files'],
  copies: ['Личные копии · {0}', 'Offline copies · {0}'],
  protected: [
    'Обложки, личные записи и незавершённые загрузки сохранятся. Для удаления отдельной офлайн-копии откройте «Облако noctlume».',
    'Covers, personal recordings and partial downloads are protected. Manage individual offline copies in noctlume Cloud.',
  ],
  pinned: [
    'Кэш нужен для воспроизводимой или закреплённой версии.',
    'The version cache is in use by the player or a pinned version.',
  ],
  cleanHelp: [
    'Удалим только кэш версий и его старые временные файлы. При подключении к сети версии можно обновить.',
    'Only the version cache and its old temporary files will be removed. Versions can be refreshed online.',
  ],
  clean: ['Освободить {0}', 'Free up {0}'],
  cleanDone: ['Освобождено · {0}. Осталось занято · {1}.', 'Freed · {0}. Still in use · {1}.'],
  retryClean: [
    'Часть файлов изменилась или занята. Проверьте расчёт повторно.',
    'Some files changed or are in use. Review the estimate again.',
  ],
  cacheFailed: [
    'Не удалось обновить расчёт. Проверьте доступ к диску и повторите.',
    'Could not update the estimate. Check disk access and try again.',
  ],
  reviewing: ['Считаем размер…', 'Calculating space…'],
  cleaning: ['Освобождаем место…', 'Freeing up space…'],
  quota: ['Лимит офлайн-копий', 'Offline storage limit'],
  unlimited: ['Без лимита', 'No limit'],
  quotaHelp: [
    'Лимит действует на новые загрузки из личного облака. Существующие копии сохранятся.',
    'The limit applies to new personal cloud downloads. Existing copies will be kept.',
  ],
  limitReached: [
    'Для записи не хватает лимита. Измените его в разделе «Кэш и офлайн-копии».',
    'The recording would exceed your limit. Adjust it in Cache and offline copies.',
  ],
  noList: ['Список недоступен', 'Playlist unavailable'],
  moreLists: ['Дополнительные плейлисты · {0}', 'Additional playlists · {0}'],
  removeUnavailable: ['Убрать недоступные списки', 'Remove unavailable playlists'],
  offlineSummary: [
    'Загружено · {0}. Пропущено записей · {1}. Недоступно списков · {2}.',
    'Downloaded · {0}. Tracks skipped · {1}. Unavailable playlists · {2}.',
  ],
  quotaSkipped: ['Не хватило места по лимиту · {0}.', 'Skipped due to the storage limit · {0}.'],
  transferPreview: ['К отправке · {0} · {1}', 'Ready to upload · {0} · {1}'],
  uploadFiles: ['Отправить файлы', 'Upload files'],
  updateNow: ['Обновить копии сейчас', 'Refresh offline copies now'],
  already: ['Уже отправлено в Яндекс или стоит в очереди', 'Already sent to Yandex or queued'],
  duplicate: ['Повтор файла', 'Duplicate file'],
  reindex: ['Требуется пересканировать папку', 'Rescan the folder first'],
  changedFile: ['Убрано из медиатеки или изменено', 'Removed from the library or changed'],
  uploadFailed: ['Не удалось отправить · {0}', 'Failed to upload · {0}'],
  resume: ['Продолжить', 'Resume'],
  stopped: ['Остановлено', 'Stopped'],
  noFiles: ['Подходящих файлов для отправки нет.', 'There are no eligible files to upload.'],
  skipInfo: ['Пропущено · {0}', 'Skipped · {0}'],
  nextRows: ['Показать ещё', 'Show more'],
  filesKept: [
    'Уже отправленные копии останутся в Яндекс Музыке.',
    'Completed uploads will stay in Yandex Music.',
  ],
  checkOffline: ['Проверить офлайн', 'Check offline files'],
  issueKind: ['Какие файлы показать', 'Show files'],
  missingFiles: ['Файлы не найдены', 'Missing files'],
  moved: ['Возможно, перемещены', 'Possibly moved'],
  pending: ['Ещё не загружены', 'Not downloaded yet'],
  detached: ['Нет в личном облаке', 'Missing from personal cloud'],
  checkKept: [
    'Плейлисты и файлы не меняются. Перенос указываем, если в медиатеке есть другая копия с тем же содержимым.',
    'This check leaves playlists and files intact. Possible moves are files with another copy of the same content in the library.',
  ],
  checkRepair: ['Выбрать новую папку', 'Choose new folder'],
  checkMessage: [
    'Выберите папку с записями. До изменения путей вы увидите найденные совпадения.',
    'Choose the folder containing your recordings. Review matches before updating any paths.',
  ],
  checkPending: [
    'Сохраните нужные записи в настройках облака noctlume.',
    'Save the recordings you need in noctlume Cloud settings.',
  ],
  checkDetached: [
    'Убедитесь, что выбран нужный профиль, и обновите список в облаке noctlume.',
    'Check your active profile and refresh the noctlume Cloud file list.',
  ],
  checkDone: ['Все проверенные файлы доступны офлайн.', 'All checked files are available offline.'],
  checkNone: ['Нет личных файлов для проверки.', 'There are no personal files to check.'],
  diskError: [
    'Не удалось завершить проверку. Подключите диск и повторите.',
    'Could not finish the check. Connect your drive and try again.',
  ],
  checkCount: ['Проверено путей · {0}', 'File locations checked · {0}'],
  checking: ['Проверяем файлы · {0} из {1}', 'Checking files · {0} of {1}'],
  checkAgain: ['Проверить снова', 'Check again'],
}

export function offlineText(key, ...argv) {
  const language = uiLocale() === 'en-US' ? 1 : 0
  return (labels[key]?.[language] || labels.reportError[language]).replace(/\{(\d+)\}/g, (_, i) =>
    typeof argv[i] === 'number' ? argv[i].toLocaleString(uiLocale()) : argv[i],
  )
}

export function sizeLabel(bytes) {
  const n = Math.max(0, Number(bytes) || 0)
  const power = n < 1024 ? 0 : n < 1024 ** 2 ? 1 : n < 1024 ** 3 ? 2 : 3
  const labels = uiLocale() === 'en-US' ? ['B', 'KiB', 'MiB', 'GiB'] : ['Б', 'КиБ', 'МиБ', 'ГиБ']
  return (n / 1024 ** power).toLocaleString(uiLocale(), { maximumFractionDigits: 1 }) + ' ' + labels[power]
}
