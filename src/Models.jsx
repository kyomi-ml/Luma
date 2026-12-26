import { useEffect, useState } from 'react'
import { HardDriveDownload, CheckCircle2 } from 'lucide-react'
import { call } from './player'
import './models.css'

const kits = {
  split: ['Разделение вокала', ['htdemucs.onnx']],
  translate: ['Перевод с английского', ['encoder_model_quantized.onnx', 'decoder_model_quantized.onnx']],
}
const mb = (n) => (n / 1048576).toFixed(1).replace('.', ',') + ' МиБ'
const pending = (r) => ['downloading', 'verifying'].includes(r.state)

// Share initial verification between panels, but never keep a stale result after a change.
let checking
function list() {
  return (checking ??= call('modelsList').finally(() => {
    checking = null
  }))
}

function Kit({ kind, rows, compact, children }) {
  const [label, ids] = kits[kind]
  const [error, warn] = useState('')
  const [confirm, ask] = useState(false)
  const [busy, wait] = useState(false)
  const items = ids.map((id) => rows[id]).filter(Boolean)
  const ready = items.length === ids.length && items.every((r) => r.state === 'ready')
  if (compact && ready) return children ?? null
  const working = items.some(pending)
  const total = items.reduce((n, r) => n + r.size, 0)
  const received = items.reduce((n, r) => n + r.bytes, 0)
  const bundled = items.every((r) => r.source === 'bundled')
  const removable = items.filter((r) => r.removable)
  const missed = items.filter((r) => r.state !== 'ready')
  const problem = error || items.find((r) => r.error)?.error
  async function perform(action, targets) {
    if (busy) return
    wait(true)
    ask(false)
    warn('')
    try {
      for (const item of targets) await call(action, item.id)
    } catch (e) {
      warn(e.message)
    } finally {
      wait(false)
    }
  }
  return (
    <section className="modelKit" aria-label={label}>
      <div className="modelTop">
        {ready ? <CheckCircle2 size={17} /> : <HardDriveDownload size={17} />}
        <strong>{label}</strong>
        <span>{mb(total)}</span>
      </div>
      <div className="modelStatus" role="status">
        {ready
          ? bundled
            ? 'Входит в Offline'
            : 'Готово на этом ПК'
          : working
            ? items.some((r) => r.state === 'downloading')
              ? 'Получено ' + mb(received)
              : 'Проверяем файлы…'
            : received
              ? 'Сохранено ' + mb(received)
              : 'Загрузка с GitHub по вашему выбору'}
      </div>
      {working && <progress max={total || 1} value={received} aria-label={label} />}
      {problem && <p role="alert">{problem}</p>}
      <div className="modelActions">
        {working ? (
          <button type="button" disabled={busy} onClick={() => perform('modelCancel', items.filter(pending))}>
            Остановить
          </button>
        ) : (
          !ready && (
            <button
              type="button"
              disabled={busy || !items.length}
              onClick={() => perform('modelInstall', missed)}
            >
              {problem ? 'Повторить загрузку' : received ? 'Продолжить загрузку' : 'Скачать модель'}
            </button>
          )
        )}
        {!working && !!removable.length && (
          <button
            type="button"
            className="modelSecondary"
            disabled={busy}
            onBlur={() => ask(false)}
            onClick={() => (confirm ? perform('modelRemove', removable) : ask(true))}
          >
            {confirm
              ? 'Подтвердить удаление'
              : bundled
                ? 'Убрать отдельную копию'
                : ready
                  ? 'Удалить модель'
                  : 'Сбросить загрузку'}
          </button>
        )}
      </div>
    </section>
  )
}

export function ModelManager({ kind, children }) {
  const [rows, set] = useState(null)
  const [error, warn] = useState('')
  const [revision, retry] = useState(0)
  useEffect(() => {
    let live = true
    const changes = {}
    warn('')
    const off = window.music.events((event, item) => {
      if (event === 'service-ready') retry((n) => n + 1)
      if (event === 'service-down') warn('Служба остановлена. После запуска продолжите загрузку.')
      if (event !== 'model' || !item?.id) return
      changes[item.id] = item
      set((old) => old && { ...old, [item.id]: item })
    })
    list()
      .then((result) => {
        if (live) set({ ...Object.fromEntries(result.map((item) => [item.id, item])), ...changes })
      })
      .catch(() => {
        if (live) warn('Не удалось проверить модели на этом компьютере.')
      })
    return () => {
      live = false
      off()
    }
  }, [revision])
  if (error)
    return (
      <p role="alert">
        {error}{' '}
        <button type="button" className="link" onClick={() => retry((n) => n + 1)}>
          Повторить
        </button>
      </p>
    )
  if (!rows) return <small role="status">Проверяем локальные модели…</small>
  return (
    <div className="modelKits">
      {(kind ? [kind] : Object.keys(kits)).map((key) => (
        <Kit key={key} kind={key} rows={rows} compact={!!kind}>
          {children}
        </Kit>
      ))}
    </div>
  )
}
