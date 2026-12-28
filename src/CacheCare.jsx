import { useEffect, useRef, useState } from 'react'
import { Button, Modal } from './panels'
import { Choice } from './Choice'
import { call } from './player'
import { offlineText as t, sizeLabel } from './offlineText.mjs'
import { quotaMiB, quotaChoices } from './offlinePlan.mjs'

function Report({ settings, change, personal, p, lists, choices, close }) {
  const [report, setReport] = useState(null)
  const [attempt, retry] = useState(0)
  const [error, warn] = useState(false)
  const [busy, working] = useState(false)
  const lock = useRef(false)
  const pinned =
    !!p?.active?.audio ||
    Object.values(choices || {}).includes('original') ||
    !!lists?.some((list) => list.pinned && list.tracks?.some((t) => t.audio))
  useEffect(() => {
    let live = true
    warn(false)
    setReport(null)
    call('cacheReport', pinned)
      .then((value) => {
        if (!value?.token) throw Error()
        if (live) setReport(value)
      })
      .catch(() => {
        if (live) warn(true)
      })
    return () => {
      live = false
    }
  }, [pinned, personal?.account?.uid, attempt])

  async function clean() {
    if (lock.current || !report?.reclaim) return
    lock.current = true
    working(true)
    try {
      const data = await call('clearCache', report.token, pinned)
      if (!data?.token) throw Error()
      setReport(data)
    } catch {
      warn(true)
    } finally {
      lock.current = false
      working(false)
    }
  }
  return (
    <Modal
      title={t('storage')}
      close={() => {
        if (!lock.current) close()
      }}
    >
      {error ? (
        <p role="alert">{t('cacheFailed')}</p>
      ) : !report ? (
        <p role="status">{t('reviewing')}</p>
      ) : (
        <>
          <p role="status">
            {report.freed !== undefined
              ? t('cleanDone', sizeLabel(report.freed), sizeLabel(report.bytes))
              : t('usage', sizeLabel(report.bytes))}
          </p>
          <div className="field">
            {t('catalogCache')}
            <strong>{sizeLabel(report.catalog)}</strong>
          </div>
          <div className="field">
            {t('covers', report.coverCount)}
            <strong>{sizeLabel(report.covers)}</strong>
          </div>
          <div className="field">
            {t('temporary')}
            <strong>{sizeLabel(report.temp)}</strong>
          </div>
          <div className="field">
            {t('copies', report.copyCount)}
            <strong>{sizeLabel(report.copies)}</strong>
          </div>
          <p>{t('space', sizeLabel(report.reclaim))}</p>
          <p>
            <small>
              {pinned && report.catalog > 0 ? t('pinned') + ' ' : ''}
              {t('protected')}
            </small>
          </p>
          {report.reclaim > 0 && (
            <p>
              <small>{t('cleanHelp')}</small>
            </p>
          )}
          {!!report.kept && <p role="status">{t('retryClean')}</p>}
        </>
      )}
      <label className="field">
        {t('quota')}
        <Choice
          value={quotaMiB(settings)}
          onChange={(e) => change({ personalQuotaMiB: Number(e.target.value) })}
        >
          {quotaChoices.map((value) => (
            <option key={value} value={value}>
              {value ? sizeLabel(value * 1024 ** 2) : t('unlimited')}
            </option>
          ))}
        </Choice>
      </label>
      <p>
        <small>{t('quotaHelp')}</small>
      </p>
      <div className="careActions">
        <Button disabled={busy} onClick={close}>
          {t('close')}
        </Button>
        {(error || !!report?.kept) && (
          <Button disabled={busy} onClick={() => retry((n) => n + 1)}>
            {t('retry')}
          </Button>
        )}
        {!error && !!report?.reclaim && (
          <Button primary disabled={busy} onClick={clean}>
            {busy ? t('cleaning') : t('clean', sizeLabel(report.reclaim))}
          </Button>
        )}
      </div>
    </Modal>
  )
}

export function CacheCare(props) {
  const [open, show] = useState(false)
  return (
    <>
      <div className="field">
        {t('storage')}
        <Button onClick={() => show(true)}>{t('manage')}</Button>
      </div>
      {open && <Report {...props} close={() => show(false)} />}
    </>
  )
}
