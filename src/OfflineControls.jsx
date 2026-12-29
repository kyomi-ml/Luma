import { useState, useRef, useLayoutEffect } from 'react'
import { Button } from './panels'
import { tr } from './uiText.mjs'
import { offlineText as t, sizeLabel } from './offlineText.mjs'
import './offline.css'

export function TransferQueue({ transfer: c }) {
  const plan = c.uploadQueue
  const send = (key) => c.run('Передача файлов', (job) => c.upload(job, key))
  const [limit, more] = useState(10)
  const preview = useRef(null)
  const requested = useRef(false)
  useLayoutEffect(() => {
    if (!plan || !requested.current || !preview.current) return
    requested.current = false
    preview.current.focus({ preventScroll: true })
    preview.current.scrollIntoView({ block: 'nearest', behavior: 'instant' })
  }, [plan])
  if (!plan)
    return (
      <Button
        disabled={!!c.busy}
        onClick={() => {
          requested.current = true
          c.run('Передача файлов', c.prepareUpload)
        }}
      >
        {tr('Загрузить мои файлы или продолжить')}
      </Button>
    )
  const skipped = Object.values(plan.excluded).reduce((a, b) => a + b, 0)
  const failed = new Set(plan.issues)
  return (
    <section className="transferPreview" ref={preview} tabIndex={-1}>
      {(plan.uncertain || plan.started) && <p role="status">{t('checkYandex')}</p>}
      <strong role="status">
        {plan.pending.length ? t('transferPreview', plan.pending.length, sizeLabel(plan.bytes)) : t('noFiles')}
      </strong>
      {skipped > 0 && (
        <details>
          <summary>{t('skipInfo', skipped)}</summary>
          {Object.entries(plan.excluded).map(([reason, n]) => (
            <p key={reason}>
              {t(reason)} · {n}
            </p>
          ))}
        </details>
      )}
      {failed.size > 0 && (
        <>
          <p>{t('uploadFailed', failed.size)}</p>
          {plan.pending
            .filter((item) => failed.has(item.key))
            .slice(0, limit)
            .map((item) => (
              <div className="field" key={item.key}>
                <span className="grow truncate">
                  {item.title || t('listTitle')}
                  <small>{item.artist}</small>
                </span>
                <button type="button" className="link" disabled={!!c.busy} onClick={() => send(item.key)}>
                  {t('retry')}
                </button>
              </div>
            ))}
          {failed.size > limit && (
            <button className="link" onClick={() => more(limit + 10)}>
              {t('nextRows')}
            </button>
          )}
        </>
      )}
      {plan.started && (
        <p>
          <small>{t('filesKept')}</small>
        </p>
      )}
      <div className="careActions">
        {!!plan.pending.length && (
          <Button primary disabled={!!c.busy} onClick={() => send()}>
            {plan.started ? t('resume') : t('uploadFiles')}
          </Button>
        )}
        <Button disabled={!!c.busy} onClick={c.clearUpload}>
          {plan.pending.length ? t('cancel') : t('close')}
        </Button>
      </div>
    </section>
  )
}
