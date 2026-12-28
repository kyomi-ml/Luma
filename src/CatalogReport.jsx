import { useEffect, useRef, useState } from 'react'
import { Button, Modal, Switch } from './panels'
import { call } from './player'
import { trStatus } from './uiText.mjs'
import { offlineText as t, sizeLabel } from './offlineText.mjs'

function candidate(track) {
  if (!track) return null
  const { id, albumId, title, artist, file, unavailable, audio, provider, source } = track
  return {
    id,
    albumId,
    title,
    artist,
    file,
    unavailable,
    audio: !!audio,
    external:
      !!(provider && provider !== 'yandex') ||
      !!(source && !/^(?:Яндекс(?:[. ]Музыка)?|Yandex(?:[. ]Music)?|Файл|На устройстве|local|catalog)$/i.test(source)),
  }
}

export function CatalogReport({ title, items, resolve, progress, close, done }) {
  const [snapshot] = useState(() => items.map((item) => candidate(resolve(item))))
  const [plan, preview] = useState(null)
  const [attempt, retry] = useState(0)
  const [files, include] = useState(false)
  const [error, warn] = useState('')
  const [pending, working] = useState(false)
  const lock = useRef(false)
  useEffect(() => {
    let live = true
    warn('')
    preview(null)
    call('catalogPreview', title, snapshot)
      .then((value) => {
        if (!Array.isArray(value?.ready) || !Array.isArray(value?.local)) throw Error()
        if (live) preview(value)
      })
      .catch(() => {
        if (live) warn(t('reportError'))
      })
    return () => {
      live = false
    }
  }, [snapshot, title, attempt])
  const count = plan ? plan.ready.length + (files ? plan.local.length : 0) : 0
  async function send() {
    if (!count || lock.current) return
    lock.current = true
    working(true)
    warn('')
    try {
      const indexes = files ? [...plan.ready, ...plan.local].sort((a, b) => a - b) : plan.ready
      const { added } = await call(
        'upload',
        title,
        indexes.map((index) => ({
          ...snapshot[index],
          stamp: plan.stamps?.[index],
        })),
      )
      done(t('created', added, snapshot.length - added))
    } catch (e) {
      warn(trStatus(e.message || t('reportError')))
    } finally {
      lock.current = false
      working(false)
    }
  }
  return (
    <Modal
      title={t('upload')}
      close={() => {
        if (!lock.current) close()
      }}
    >
      {plan ? (
        <>
          <p className="truncate" title={title}>
            {t('summary', title, count, snapshot.length)}
          </p>
          <div className="field">
            {t('catalog')}
            <strong>{plan.ready.length}</strong>
          </div>
          {plan.local.length > 0 && (
            <>
              <Switch
                label={t('include') + ' · ' + plan.local.length + ' · ' + sizeLabel(plan.bytes)}
                value={files}
                onChange={(v) => {
                  if (!lock.current) include(v)
                }}
              />
              <p>
                <small>{t('rights')}</small>
              </p>
            </>
          )}
          {snapshot.length > count && (
            <details>
              <summary>
                {t('kept')} · {snapshot.length - count}
              </summary>
              <ul>
                {!files && plan.local.length > 0 && (
                  <li>
                    {t('files')} · {plan.local.length}
                  </li>
                )}
                {Object.entries(plan.excluded).map(([reason, n]) => (
                  <li key={reason}>
                    {t(reason)} · {n}
                  </li>
                ))}
              </ul>
            </details>
          )}
          <p>
            <small>{t('excluded')}</small>
          </p>
          <Button primary disabled={!count || pending || !!progress} onClick={send}>
            {trStatus(progress) || t('create')}
          </Button>
        </>
      ) : (
        !error && <p role="status">{t('examining')}</p>
      )}
      {error && <p role="alert">{error}</p>}
      {!plan && error && <Button onClick={() => retry((n) => n + 1)}>{t('retry')}</Button>}
    </Modal>
  )
}
