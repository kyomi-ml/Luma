import { uiLocale } from './uiText.mjs'

const words = {
  discord: ['Показывать трек в Discord', 'Show track in Discord'],
  discordLyrics: ['Строка песни в Discord', 'Current lyric in Discord'],
  discordLimit: [
    'Строка видна в карточке активности. Discord может пропускать быстрые строки.',
    'The line appears in your activity card. Discord may skip rapid changes.',
  ],
  discordHelp: ['Для статуса «Слушает Luma» запустите приложение Discord на ПК.', 'Open the Discord desktop app to show “Listening to Luma”.'],
  advanced: ['Дополнительно', 'Advanced'],
  ownApp: ['Оставьте поле пустым для Luma или укажите ID своего приложения Discord.', 'Leave blank for Luma or enter your own Discord application ID.'],
  windows: ['Smooth и виджеты Windows', 'Smooth and Windows widgets'],
  smoothLyrics: ['Строка песни в Smooth и Windows', 'Current lyric in Smooth and Windows'],
  smoothHelp: [
    'Трек и управление доступны через Windows. Если включить текст, все системные виджеты увидят текущую строку вместо исполнителя. На паузе вернётся имя исполнителя.',
    'Windows provides track info and controls. With lyrics on, all system widgets show the current line in place of the artist. Pausing restores the artist.',
  ],
  currentLine: ['Текущая строка', 'Current line'],
  noLine: [
    'Нужен синхронный текст из каталога или тегов файла. Личные правки и тексты из редактора скрыты.',
    'Play a track with timed lyrics from the catalog or file tags. Personal edits and texts imported in the editor stay private.',
  ],
  widgetFiles: ['Файлы для виджетов', 'Widget files'],
  widgetActive: ['Обновляются', 'Live'],
  widgetHelp: [
    'Локальные TXT и JSON для OBS, Rainmeter и других программ. Файлы доступны приложениям на этом ПК. При выходе или приватном прослушивании Luma убирает их.',
    'Local TXT and JSON for OBS, Rainmeter and other apps on this PC. Luma removes these files on exit and during private listening.',
  ],
  widgetTrack: ['Сохранять текущий трек', 'Write current track info'],
  widgetLyrics: ['Записывать строку песни', 'Write current lyric'],
  widgetTitle: ['Трек', 'Track'],
  widgetLine: ['Строка', 'Lyric'],
  widgetWaiting: ['Пути к файлам появятся при воспроизведении доступного трека.', 'File paths appear when you play an eligible track.'],
  widgetError: ['Не удалось записать файлы. Проверьте доступ к папке %LOCALAPPDATA%\\Luma.', 'Could not write files. Check access to %LOCALAPPDATA%\\Luma.'],
  artist: ['Показывать исполнителя', 'Show artist'],
  cover: ['Показывать обложку Яндекс Музыки', 'Show Yandex Music artwork'],
  noPublicCover: [
    'У трека нет публичной обложки Яндекс Музыки. Картинки с компьютера остаются на нём.',
    'This track has no public Yandex Music artwork. Local images stay on your computer.',
  ],
  hidden: ['В приватном режиме данные скрыты.', 'Hidden during private listening.'],
  hiddenSong: [
    'Эта запись останется скрытой до смены трека.',
    'This recording stays hidden until the track changes.',
  ],
  obs: ['Источник для OBS', 'OBS browser source'],
  active: ['Включён', 'Enabled'],
  second: ['с', 's'],
  obsNote: [
    'Локальная страница и JSON с названием, исполнителем и прогрессом для этого ПК. На паузе источник пуст.',
    'Local page and JSON with track title, artist and progress for this PC. Pausing clears the source.',
  ],
  obsOn: ['Включить до выхода', 'Enable for this session'],
  obsOff: ['Отключить источник', 'Disable source'],
  obsCancel: ['Отменить запуск', 'Cancel start'],
  obsFailed: [
    'Источник OBS недоступен. Попробуйте включить его снова.',
    'OBS source unavailable. Try enabling it again.',
  ],
  obsLinks: ['Показать адреса', 'Show addresses'],
  obsPage: ['Страница для OBS', 'OBS page'],
  obsDetails: [
    'Вставьте адрес страницы в источник «Браузер». Не публикуйте его. При отключении или приватном режиме адрес перестанет действовать.',
    'Paste the page URL into a Browser Source. Keep it private. Turning the source off or entering private mode revokes the URL.',
  ],
  copy: ['Скопировать', 'Copy'],
  copied: ['Адрес скопирован', 'Address copied'],
  copyManual: ['Нажмите Ctrl+C, чтобы скопировать адрес.', 'Press Ctrl+C to copy the address.'],
  files: ['История для Last.fm и ListenBrainz', 'History for Last.fm and ListenBrainz'],
  fileNote: [
    'Сохраните файл для ручного импорта в совместимый клиент. Luma никуда не отправляет историю.',
    'Save a file to import manually with a compatible client. Luma never uploads your history.',
  ],
  criteria: [
    'За 14 дней, без повторного экспорта в тот же формат. Только записи длиннее 30 секунд, если прослушано хотя бы полтрека или 4 минуты.',
    'Last 14 days, excluding launches already saved in this format. Tracks over 30 seconds qualify after half their duration or 4 minutes of actual listening.',
  ],
  preview: ['Предпросмотр', 'Preview'],
  previewing: ['Проверяем историю…', 'Checking history…'],
  consent: [
    'Сохранить названия, исполнителей, длительность и время запуска для',
    'Include titles, artists, durations and start times for',
  ],
  empty: ['Новых подходящих прослушиваний нет.', 'No new eligible listens.'],
  fail: ['Не удалось подготовить историю. Попробуйте снова.', 'Could not prepare your history. Try again.'],
  saveFail: [
    'Не удалось сохранить файл. Повторите попытку или очистите список.',
    'Could not save your file. Retry or clear the selection.',
  ],
  saved: ['Файл сохранён', 'File saved'],
  cancelled: [
    'Сохранение отменено. Выбор сохранён до закрытия раздела.',
    'Save cancelled. Selection kept until you close this section.',
  ],
  more: [
    'Показана первая часть. Для остальных записей откройте следующий предпросмотр после сохранения.',
    'First batch only. Preview again after saving to see more.',
  ],
  save: ['Сохранить', 'Save'],
  clear: ['Очистить выбор', 'Clear selection'],
  previous: ['Назад', 'Previous'],
  next: ['Далее', 'Next'],
  count: ['Прослушиваний', 'Listens'],
}

export function linkText(key) {
  return words[key][uiLocale() === 'en-US' ? 1 : 0]
}
