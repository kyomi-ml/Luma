import { useEffect, useState } from 'react'
import { Button } from './panels'
import { tr, uiLocale } from './uiText.mjs'
import { startup, startupSummary } from './performanceMeasure.mjs'
import { readMemory, recordPerformance, usePerformanceSession } from './performanceSession'
import { coverQueue } from './coverQueue.mjs'
import './performance.css'

const say = (ru, en) => uiLocale() === 'en-US' ? en : ru
const number = (n) => Number.isFinite(n) ? n.toLocaleString(uiLocale(), { maximumFractionDigits: 1 }) : '—'
const bytes = (n) => n == null ? '—' : number(n / 1048576) + say(' МиБ', ' MiB')

export function MotionControls({ toggle, reduced, settings }) {
  return (
    <>
      {toggle(say('Анимации интерфейса', 'Interface animations'), 'motion', true)}
      {toggle(say('Движение фона', 'Background motion'), 'backgroundMotion', true)}
      {reduced ? <small>{say('Windows ограничивает анимации. Ваши настройки сохранены.',
        'Windows is reducing motion. Your preferences are saved.')}</small>
        : settings.motion === false && <small>{say('Чтобы фон двигался, включите анимации интерфейса.',
          'Enable interface animations to animate the background.')}</small>}
    </>
  )
}

function StartTimes({ settings, change }) {
  const values = startup.snapshot()
  const ref = startupSummary(settings.performanceReference)
  if (!values) return <p>{say('Замер запуска недоступен.', 'Startup measurement unavailable.')}</p>
  const labels = {
    profile: say('Открытие профиля', 'Open profile'), library: say('База и чтение данных', 'Database and data load'),
    storage: say('Хранилище целиком', 'Total storage time'), firstFrame: say('Первый кадр ≈', 'First frame ≈'),
    interactive: say('Готовность ввода', 'Input ready'),
  }
  return (
    <>
      <table>
        <caption>{say('Запуск · мс', 'Startup · ms')}</caption>
        <thead><tr><th>{say('Этап', 'Stage')}</th><th>{say('Сейчас', 'Now')}</th><th>{say('Образец', 'Saved')}</th></tr></thead>
        <tbody>
          {Object.entries(labels).map(([key, label]) => (
            <tr key={key}><th scope="row">{label}</th><td>{number(values[key])}</td><td>{number(ref?.[key])}</td></tr>
          ))}
        </tbody>
      </table>
      <small>{say('Время до первого кадра и готовности ввода отсчитывается с загрузки WebView. Сохраните холодный запуск и откройте тот же профиль повторно для сравнения.',
        'First frame and input readiness are measured from WebView navigation. Save a cold start and reopen this profile to compare.')}</small>
      <div className="hrow actions">
        <Button onClick={() => change({ performanceReference: values })}>
          {ref ? say('Обновить образец', 'Replace baseline') : say('Запомнить запуск', 'Save baseline')}
        </Button>
        {ref && <Button onClick={() => change({ performanceReference: null })}>{say('Забыть', 'Clear')}</Button>}
      </div>
    </>
  )
}

function Memory() {
  const [values, set] = useState()
  const [version, refresh] = useState(0)
  useEffect(() => {
    let disposed = false
    readMemory().then((memory) => {
      if (!disposed) set({ memory, covers: coverQueue.stats() })
    })
    return () => { disposed = true }
  }, [version])
  if (!values) return <small role="status">{say('Измеряю…', 'Measuring…')}</small>
  const { memory, covers } = values
  const lines = [
    [say('Браузер', 'Browser'), memory.browserBytes],
    [say('Отрисовка', 'Renderer'), memory.rendererBytes],
    [say('Процесс GPU', 'GPU process'), memory.gpuProcessBytes],
    [say('Обложки ≈', 'Cover estimate'), covers.retainedBytes],
  ]
  return (
    <>
      <table>
        <caption>{say('Оперативная память', 'RAM')}</caption>
        <tbody>{lines.map(([label, amount]) =>
          <tr key={label}><th scope="row">{label}</th><td>{bytes(amount)}</td></tr>)}</tbody>
      </table>
      <small>{say('Рабочие наборы процессов WebView2 могут пересекаться. Прочерк означает, что измерение недоступно. Видеопамять и кэш на диске сюда не входят.',
        'WebView2 working sets may overlap. A dash means unavailable. VRAM and disk cache are excluded.')}</small>
      <small>{say('Обложек в памяти', 'Covers retained')} · {covers.retainedCount}. {say('Мягкий лимит',
        'Soft limit')} · {bytes(covers.limitBytes)}. {say('Текущая и видимые обложки остаются при превышении лимита.',
          'Current and visible covers stay available above the limit.')}</small>
      <Button onClick={() => { set(undefined); refresh((n) => n + 1) }}>{say('Измерить снова', 'Measure again')}</Button>
    </>
  )
}

function Capture({ session, reference }) {
  const [status, set] = useState('')
  if (session.phase === 'idle') return (
    <>
      <p>{say('Начните замер и повторите действие, при котором изображение дёргается. Вернитесь сюда в течение минуты или дождитесь автоматической остановки.',
        'Start a recording and repeat the action that stutters. Come back here within a minute or let recording stop automatically.')}</p>
      <small>{say('Только интервалы кадров, задержка ввода, память и время запуска. Всё остаётся на устройстве.',
        'Only frame intervals, input delay, memory and startup timings. Everything stays on this device.')}</small>
      <Button onClick={() => { set(''); recordPerformance(reference) }}>{say('Начать замер', 'Start recording')}</Button>
    </>
  )
  if (session.phase === 'recording') return (
    <>
      <p role="status">{say('Идёт запись видимых кадров и задержки ввода. Автостоп через минуту после начала.',
        'Recording visible frames and input delay. Stops automatically after one minute.')}</p>
      <Button onClick={session.finish}>{say('Завершить замер', 'Stop recording')}</Button>
    </>
  )
  if (session.phase === 'finishing') return <small role="status">{say('Готовлю отчёт…', 'Preparing report…')}</small>
  const { report } = session
  const { framesMs, inputMs, worstMs } = report
  const json = JSON.stringify(report, null, 2)
  const actions = {
    navigation: say('Навигация', 'Navigation'), window: say('Окно', 'Window'), menu: say('Меню', 'Menu'),
    scroll: say('Прокрутка', 'Scroll'), keyboard: say('Клавиши', 'Keyboard'),
    seek: say('Перемотка', 'Seeking'), other: say('Прочее', 'Other'),
  }
  async function save() {
    if (status === 'busy') return
    set('busy')
    try {
      const ok = await window.music.call('saveDocument', { kind: 'diagnostics', text: json })
      set(ok ? 'done' : '')
    } catch { set('error') }
  }
  return (
    <>
      <table>
        <caption>{say('Время · мс', 'Timing · ms')}</caption>
        <thead><tr><th>{say('Метрика', 'Metric')}</th>
          <th>{say('Кадры', 'Frames')}</th><th>{say('Ввод', 'Input')}</th></tr></thead>
        <tbody>{[['p50', say('Медиана', 'Median')], ['p95', 'p95'], ['p99', 'p99'], ['max', say('Максимум', 'Max')]]
          .map(([key, label]) => <tr key={key}>
            <th scope="row">{label}</th><td>{number(framesMs[key])}</td><td>{number(inputMs[key])}</td>
          </tr>)}</tbody>
      </table>
      <small>{say('Кадров', 'Frames')} · {number(framesMs.count)}. {say('Событий ввода', 'Input events')} · {number(inputMs.count)}.
        {' '}{say('Для ввода измеряется время до начала обработки нажатия или прокрутки.',
          'Input delay measures time until handling a press or scroll begins.')}</small>
      {framesMs.count > 0 && <table>
        <caption>{say('Самые длинные интервалы после действий · мс', 'Longest intervals after actions · ms')}</caption>
        <tbody>{Object.entries(worstMs).sort((a, b) => b[1] - a[1]).map(([key, value]) =>
          <tr key={key}><th scope="row">{actions[key]}</th><td>{number(value)}</td></tr>)}</tbody>
      </table>}
      <details className="perfReview">
        <summary>{say('Проверить отчёт', 'Review report')}</summary>
        <pre tabIndex={0}>{json}</pre>
        <Button disabled={status === 'busy'} onClick={save}>{say('Сохранить JSON', 'Save JSON')}</Button>
        {status === 'done' && <small role="status">{say('Отчёт сохранён', 'Report saved')}</small>}
        {status === 'error' && <small role="alert">{say('Не удалось сохранить. Выберите другую папку.',
          'Could not save. Choose another folder.')}</small>}
      </details>
      <Button disabled={status === 'busy'} onClick={session.discard}>{say('Удалить замер', 'Discard recording')}</Button>
    </>
  )
}

function Fold({ title, children, initial = false }) {
  const [open, set] = useState(initial)
  return (
    <details className="perfTools" open={open} onToggle={(e) => {
      if (e.currentTarget === e.target) set(e.currentTarget.open)
    }}>
      <summary>{title}</summary>
      {open && <div>{children}</div>}
    </details>
  )
}

export function PerformanceControls({ resources, settings, change, toggle }) {
  const { preview, reason, setPreview } = resources
  const session = usePerformanceSession()
  useEffect(() => () => setPreview(false), [setPreview])
  useEffect(() => {
    if (reason !== 'preview' && preview) setPreview(false)
  }, [reason, preview, setPreview])
  const reasons = {
    manual: say('Экономия включена', 'Power saving on'),
    battery: say('Экономия от батареи', 'Saving power on battery'),
    fullscreen: say('Экономия при полноэкранном приложении', 'Saving power for a full-screen app'),
  }
  return (
    <>
      {toggle(tr('Экономичный режим'), 'eco', false)}
      <p>{say('Фон станет менее детальным и будет обновляться реже. Через четыре секунды без действий фон и волна на главной замрут. Фоновое видео остановится. Звук и управление останутся прежними.',
        'Lowers background detail and frame rate. The background and home wave freeze after four idle seconds. Background video pauses. Audio and input stay the same.')}</p>
      <div className="hrow actions">
        {reasons[reason] ? <small role="status">{reasons[reason]}</small> :
          <Button aria-pressed={preview} onClick={() => setPreview(!preview)}>
            {preview ? say('Завершить просмотр', 'Stop preview') : say('Попробовать на 10 секунд', 'Try for 10 seconds')}
          </Button>}
      </div>
      <Fold title={say('Автоматическая экономия', 'Automatic power saving')}>
        {toggle(say('При работе от батареи', 'On battery power'), 'batterySaver')}
        {toggle(say('Когда другое приложение на весь экран', 'When another app is full-screen'), 'fullscreenSaver')}
        <small>{say('Режим выключится автоматически, когда выбранные условия перестанут действовать.',
          'Only enabled conditions affect power saving. Normal rendering resumes when they end.')}</small>
        {resources.unavailable && <small role="status">{say('Состояние системы недоступно. Проверю ещё раз позже.',
          'System status unavailable. Will retry shortly.')}</small>}
      </Fold>
      <h3>{say('Локальная диагностика', 'Local diagnostics')}</h3>
      <Fold title={say('Плавность и ввод', 'Frame pacing and input')} initial={session.phase !== 'idle'}>
        <Capture session={session} reference={settings.performanceReference} />
      </Fold>
      <Fold title={say('Время запуска', 'Startup time')}>
        <StartTimes settings={settings} change={change} />
      </Fold>
      <Fold title={say('Память и обложки', 'Memory and covers')}><Memory /></Fold>
    </>
  )
}
