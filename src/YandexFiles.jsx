import { useState, useRef, useEffect, useLayoutEffect } from 'react'
import { tr } from './uiText.mjs'
import { Button, Switch } from './panels'
import { call } from './player'
import { writer } from './storage.mjs'
import { reviewUploads, uploadPlan } from './offlinePlan.mjs'
import { offlineText as offlineLabel } from './offlineText.mjs'
import { TransferQueue } from './OfflineControls'

const rpc = (op, data = {}) => call('yandexFiles', { op, ...data })
export function useYandexFiles({ account, files, settings, change, notice, refreshCatalog }) {
  const [busy, progress] = useState('')
  const [problem, warn] = useState('')
  const [fileReport, setFileReport] = useState('')
  const [uploadQueue,setUploadQueue] = useState(null)
  const activeProfile = useRef(null)
  activeProfile.current = account?.uid
  const task = useRef(null)
  const library = useRef(files)
  useLayoutEffect(() => {
    if (files === library.current) return
    library.current = files
    const review = reviewUploads(files)
    task.current?.reviewUpload?.(review)
    setUploadQueue(review)
  }, [files])
  const auto = settings.yandexFilesAuto === true
  const paused = !!account?.offline || !!settings.privateMode
  const stop = () => {
    if (task.current) task.current.cancelled = true
    rpc('cancel').catch(() => {})
  }
  async function run(label, fn, automatic = false) {
    if (task.current) return
    const action = (task.current = { cancelled: false, automatic })
    progress(label)
    warn('')
    try {
      const completed = await fn(action)
      if (completed !== false && !action.cancelled && !automatic)
        notice(tr('Яндекс Музыка') + ' · ' + tr(label) + tr(' — готово'))
    } catch (e) {
      if (!action.cancelled) warn(e.message)
    } finally {
      if (task.current === action) {
        task.current = null
        progress('')
      }
    }
  }
  async function prepareUpload(job) {
    await writer.flush()
    if (job.cancelled) return
    const { files: existing, uncertain } = await rpc('files', { destination: 'yandex', automatic: job.automatic })
    if (job.cancelled) return
    const known = new Set(existing.map((t) => t.id))
    const records = job.automatic ? files.filter((t) => !known.has(t.digest)) : files
    const keys = [...new Set(records.map((t) => t.file).filter(Boolean))]
    const sizes = []
    for (let i = 0; i < keys.length; i += 100000) {
      const result = await rpc('owned', { sizes: true, keys: keys.slice(i, i + 100000) })
      if (job.cancelled) return
      for (const item of result) sizes.push(item)
    }
    let plan = uploadPlan(records, sizes, existing, job.automatic)
    if (uncertain) plan.uncertain = uncertain
    if (files !== library.current) plan = reviewUploads(library.current)(plan)
    if (job.automatic) return plan
    if (activeProfile.current === account?.uid) {
      setFileReport('')
      setUploadQueue(plan)
    }
    return false
  }
  async function upload(job, only) {
    let plan = job.automatic ? await prepareUpload(job) : uploadQueue
    if (!plan || job.cancelled) return
    const rows = only ? plan.pending.filter((t) => t.key === only) : plan.pending
    const complete = new Set()
    let retained = null
    let sending = null
    job.reviewUpload = (review) => {
      const revised = review(plan, complete)
      if (revised === plan) return
      plan = revised
      retained = new Set(plan.pending)
      if (sending && !retained.has(sending)) {
        rpc('cancel', { uploadKey: sending.key }).catch(() => {})
        sending = null
      }
    }
    if (files !== library.current) job.reviewUpload(reviewUploads(library.current))
    let known = new Set()
    if (!job.automatic) {
      await writer.flush()
      if (job.cancelled) return
      const { files: existing } = await rpc('files', { destination: 'yandex' })
      known = new Set(existing.map((t) => t.id))
    }
    let checked = 0,
      sent = 0,
      failed = 0
    const issues = new Set(plan.issues)
    let failure = ''
    for (const t of rows) {
      if (job.cancelled || activeProfile.current !== account?.uid) break
      if (retained && !retained.has(t)) continue
      checked++
      if (known.has(t.digest)) {
        complete.add(t.key)
        issues.delete(t.key)
        continue
      }
      progress(tr('Отправка · проверено ') + checked + ' / ' + rows.length + tr(' · отправлено ') + sent)
      try {
        sending = t
        const { id } = await rpc('upload', {
          ...t, destination: 'yandex', automatic: job.automatic,
          retryUnconfirmed: !job.automatic && (!!plan.uncertain || issues.has(t.key) || plan.started === true),
        })
        known.add(id)
        complete.add(t.key)
        issues.delete(t.key)
        sent++
      } catch (e) {
        if (job.cancelled) break
        if (retained && !retained.has(t)) continue
        issues.add(t.key)
        failure = tr(e.message)
        if (++failed >= 3) break
      } finally {
        sending = null
      }
    }
    job.reviewUpload = null
    if (activeProfile.current !== account?.uid) return
    const pending = plan.pending.filter((t) => !complete.has(t.key))
    const bytes = pending.reduce((sum, t) => sum + t.expectedSize, 0)
    const retry = pending.filter((t) => issues.has(t.key)).map((t) => t.key)
    if (!job.automatic)
      setUploadQueue(pending.length ? { ...plan, pending, bytes, issues: retry, started: true } : null)
    setFileReport(
      tr('Мои файлы · проверено ') +
        checked +
        ' / ' +
        rows.length +
        tr(' · отправлено ') +
        sent +
        (plan.excluded.reindex ? tr(' · требуется пересканировать ') + plan.excluded.reindex : '') +
        (plan.excluded.changedFile ? ' · ' + offlineLabel('changedFile') + ' · ' + plan.excluded.changedFile : '') +
        (retry.length ? tr(' · ошибок ') + retry.length : '') +
        (job.cancelled ? ' · ' + offlineLabel('stopped') : ''),
    )
    if (sent) refreshCatalog?.()
    if (job.cancelled) return
    if (failure && retry.length) throw Error(tr('Не всё отправлено. ') + failure)
    if (retry.length || plan.excluded.changedFile) return false
  }

  useEffect(() => {
    setFileReport('')
    setUploadQueue(null)
    warn('')
    return () => { if (task.current) stop() }
  }, [account?.uid])
  useEffect(() => {
    if (paused || (!auto && task.current?.automatic)) {
      if (task.current) stop()
    }
    if (!account?.uid || paused || !auto || !files.length) return
    let timer
    const synchronize = () => {
      clearTimeout(timer)
      if (!navigator.onLine) return
      if (task.current) {
        timer = setTimeout(synchronize, 3000)
        return
      }
      void run('Передача файлов', upload, true)
    }
    timer = setTimeout(synchronize, 2200)
    const repeat = setInterval(synchronize, 300000)
    window.addEventListener('online', synchronize)
    return () => {
      clearTimeout(timer)
      clearInterval(repeat)
      window.removeEventListener('online', synchronize)
    }
  }, [account?.uid, paused, auto, files])
  return { account, run, busy, problem, stop, upload, prepareUpload, uploadQueue,
    clearUpload: () => setUploadQueue(null), fileReport, paused, auto, change }
}

export function YandexFiles({ transfer: c }) {
  if (!c.account) return null
  return (
    <section className="yandexFiles">
      <h3>{offlineLabel('yandexFiles')}</h3>
      <Switch
        label={offlineLabel('yandexAuto')}
        value={c.auto}
        onChange={(value) => {
          if (!value) c.stop()
          c.change({ yandexFilesAuto: value })
        }}
      />
      <p>{offlineLabel('yandexDestination')} {offlineLabel('rights')}</p>
      {c.fileReport && <p role="status">{c.fileReport}</p>}
      {c.paused ? <p role="status">{offlineLabel('uploadPaused')}</p> : <TransferQueue transfer={c}/>}
      {c.busy && <div className="careActions"><span role="status">{tr(c.busy)}</span>
        <Button onClick={c.stop}>{tr("Остановить")}</Button></div>}
      {c.problem && <p role="alert">{tr(c.problem)}</p>}
    </section>
  )
}
