import { useState, useRef, useLayoutEffect } from 'react'
import { Button } from './panels'
import { tr } from './uiText.mjs'
import { offlineText as t, sizeLabel } from './offlineText.mjs'
import './offline.css'

export function TransferQueue({ cloud: c }) {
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

export function FollowLists({ cloud: c }) {
  const [limit, more] = useState(20)
  const [expanded, show] = useState(false)
  const choices = c.snapshot.data.playlists.filter((l) => l.id !== c.follow)
  const chosen = new Set(c.followed.slice(1))
  const valid = new Set(choices.map((l) => l.id))
  const available = [...chosen].filter((id) => valid.has(id))
  const change = (personalLists) => c.change({ personalLists })
  return (
    <div className="transferFollow">
      {(choices.length > 0 || chosen.size > 0) && (
        <div>
          <button type="button" className="link" aria-expanded={expanded} onClick={() => show(!expanded)}>
            {t('moreLists', chosen.size)}
          </button>
          {expanded && (
            <>
              {choices.slice(0, limit).map((list) => (
                <label key={list.id} className="field">
                  <span className="grow truncate" dir="auto" title={list.title}>
                    {list.title}
                  </span>
                  <input
                    type="checkbox"
                    role="switch"
                    checked={chosen.has(list.id)}
                    onChange={(event) =>
                      change(
                        event.target.checked
                          ? [...chosen, list.id]
                          : [...chosen].filter((id) => id !== list.id),
                      )
                    }
                  />
                </label>
              ))}
              {choices.length > limit && (
                <button type="button" className="link" onClick={() => more(limit + 20)}>
                  {t('nextRows')}
                </button>
              )}
              {chosen.size > available.length && (
                <button type="button" className="link" onClick={() => change(available)}>
                  {t('removeUnavailable')}
                </button>
              )}
            </>
          )}
        </div>
      )}
      <button
        className="link"
        type="button"
        disabled={!!c.busy || c.paused}
        onClick={() => c.run('На устройство', c.updateOffline)}
      >
        {t('updateNow')}
      </button>
      {!!c.offlineReport && <p role="status">{c.offlineReport}</p>}
    </div>
  )
}
