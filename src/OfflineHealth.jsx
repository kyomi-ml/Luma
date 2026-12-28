import { useState, useRef, useEffect, useMemo } from 'react'
import { FolderSearch, ChevronLeft, ChevronRight } from 'lucide-react'
import { Choice } from './Choice'
import { Button, IconButton } from './panels'
import { call } from './player'
import { offlineText as t } from './offlineText.mjs'
import { offlineInventory, offlineIssues } from './offlinePlan.mjs'
import './offline.css'

const pageSize = 32
export function OfflineHealth({ files, lists, personal, scan, close, back }) {
  const [attempt, retry] = useState(0)
  const [missing, setMissing] = useState(null)
  const [progress, setProgress] = useState(0)
  const [error, warn] = useState(false)
  const [filter, choose] = useState('')
  const [page, go] = useState(0)
  const scroller = useRef(null)
  const inventory = useMemo(() => offlineInventory(files, lists || []), [files, lists])
  const groups = useMemo(
    () => missing && offlineIssues(inventory, missing, personal?.remote || [], personal?.local || []),
    [inventory, missing, personal?.remote, personal?.local],
  )
  const options = groups ? Object.keys(groups).filter((key) => groups[key].length) : []
  const active = options.includes(filter) ? filter : options[0]
  const rows = groups?.[active] || []
  const pages = Math.ceil(rows.length / pageSize)
  const current = Math.max(0, Math.min(page, pages - 1))
  const repair = active === 'moved' || active === 'missing'
  useEffect(() => {
    if (scroller.current) scroller.current.scrollTop = 0
  }, [active, current])
  useEffect(() => {
    const check = crypto.randomUUID()
    let live = true
    warn(false)
    setProgress(0)
    setMissing(null)
    go(0)
    async function run() {
      const keys = [...inventory.local.keys()]
      const unavailable = []
      for (let i = 0; i < keys.length; i += 2048) {
        const result = await call('offlineAvailability', check, keys.slice(i, i + 2048))
        if (!live) return
        if (!Array.isArray(result)) throw Error()
        unavailable.push(...result)
        setProgress(Math.min(keys.length, i + 2048))
      }
      if (live) setMissing(unavailable)
    }
    run().catch(() => {
      if (live) warn(true)
    })
    return () => {
      live = false
      call('cancelAvailability', check).catch(() => {})
    }
  }, [inventory, attempt])
  return (
    <section className="fileHealth offlineHealth">
      <div className="healthBar">
        <Button autoFocus onClick={back}>
          {t('back')}
        </Button>
        <strong>{t('checkOffline')}</strong>
        {(groups || error) && <Button onClick={() => retry((n) => n + 1)}>{t('checkAgain')}</Button>}
      </div>
      {error ? (
        <p role="alert">{t('diskError')}</p>
      ) : !groups ? (
        <p role="status">{t('checking', progress, inventory.local.size)}</p>
      ) : (
        <>
          <div className="healthBar">
            <small role="status">{t('checkCount', inventory.local.size)}</small>
            {!!active && (
              <Choice
                aria-label={t('issueKind')}
                value={active}
                onChange={(event) => {
                  go(0)
                  choose(event.target.value)
                }}
              >
                {options.map((key) => (
                  <option key={key} value={key}>
                    {t(key === 'missing' ? 'missingFiles' : key)} · {groups[key].length}
                  </option>
                ))}
              </Choice>
            )}
          </div>
          {!active ? (
            <p>{t(inventory.local.size || personal?.local?.length ? 'checkDone' : 'checkNone')}</p>
          ) : (
            <>
              <small>{t('checkKept')}</small>
              <div className="healthBar">
                <small className="grow">
                  {t(repair ? 'checkMessage' : active === 'pending' ? 'checkPending' : 'checkDetached')}
                </small>
                {repair && (
                  <Button
                    primary
                    icon={FolderSearch}
                    disabled={!!scan.job || scan.busy || !!scan.offline}
                    onClick={() => {
                      close()
                      scan.action('libraryChoose', { mode: 'repair' })
                    }}
                  >
                    {t('checkRepair')}
                  </Button>
                )}
              </div>
              <div className="healthRows" ref={scroller}>
                {rows.slice(current * pageSize, (current + 1) * pageSize).map((row, i) => (
                  <div className="healthRow" key={i}>
                    <span className="grow">
                      <strong className="truncate">{row.title || t('listTitle')}</strong>
                      <small className="truncate">{row.artist}</small>
                    </span>
                  </div>
                ))}
              </div>
              {pages > 1 && (
                <div className="healthBar">
                  <IconButton
                    title={t('previous')}
                    icon={ChevronLeft}
                    disabled={!current}
                    onClick={() => go(current - 1)}
                  />
                  <small>
                    {current + 1} / {pages}
                  </small>
                  <IconButton
                    title={t('next')}
                    icon={ChevronRight}
                    disabled={current + 1 >= pages}
                    onClick={() => go(current + 1)}
                  />
                </div>
              )}
            </>
          )}
        </>
      )}
    </section>
  )
}
