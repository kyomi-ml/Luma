import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { ImagePlus, Trash2 } from 'lucide-react'
import { windowHidden } from './windowMotion'
import { materialCaption, materialStore, prepareMaterial, readMaterial } from './backgroundMedia.mjs'
import { transferBackground } from './backgroundTransfer.mjs'
import { lookText as text } from './appearanceText.mjs'
import { Button } from './panels'

// The SQLite settings contain only a random marker. A restored or newly
// created profile cannot inherit a different user's blob by reusing a row ID.
export function useMaterial(profile, settings, change) {
  const owner = Number.isSafeInteger(profile.owner) ? String(profile.owner) : ''
  const epoch = profile.epoch
  const binding = owner + '/' + epoch
  const id = settings.materialId
  const [saved, setSaved] = useState(null)
  const [missing, markMissing] = useState(false)
  const current = useRef(binding)
  current.current = binding
  useEffect(() => {
    markMissing(false)
    if (!id || !owner || (saved?.marker === id && saved.owner === owner && saved.epoch === epoch)) return
    let active = true
    readMaterial(owner, id).then(
      (media) => {
        if (active) setSaved({ ...media, owner, epoch, fromStore: true })
      },
      () => {
        if (active) markMissing(true)
      },
    )
    return () => {
      active = false
    }
  }, [owner, epoch, id])
  const media = saved?.owner === owner && saved.epoch === epoch && saved.marker === id ? saved : null
  async function apply(file) {
    if (!owner) throw Error('storage')
    // Native imports are keyed by this marker. A new blob needs a new key.
    const marker = file ? crypto.randomUUID() : null
    const material = file && { ...file, marker }
    await materialStore(owner, material, id)
    if (binding !== current.current) return
    setSaved(material && { ...material, owner, epoch })
    markMissing(false)
    change({ materialId: marker })
  }
  return { owner, media, missing, apply, fail: () => markMissing(true) }
}

export function BackgroundLayer({ media, motion, fail, preview = false }) {
  const ref = useRef()
  useLayoutEffect(() => {
    const node = ref.current
    const url = URL.createObjectURL(media.blob)
    if (media.video) {
      node.defaultMuted = node.muted = true
      node.volume = 0
    }
    // Let Windows validate and copy only a saved, successfully displayed
    // background. A failed transfer must never hide the working classic one.
    const lifetime = new AbortController()
    if (!preview && media.fromStore && window.__TAURI__) {
      node.addEventListener(
        media.video ? 'loadeddata' : 'load',
        () => transferBackground(media, window.music.call, lifetime.signal).catch(() => {}),
        { once: true, signal: lifetime.signal },
      )
    }
    node.src = url
    return () => {
      lifetime.abort()
      if (media.video) node.pause()
      node.removeAttribute('src')
      if (media.video) node.load()
      URL.revokeObjectURL(url)
    }
  }, [media, preview])
  useEffect(() => {
    if (!media.video) return
    const node = ref.current
    const contrast = matchMedia('(forced-colors: active), (prefers-contrast: more)')
    function sync() {
      if (
        !motion ||
        contrast.matches ||
        windowHidden() ||
        document.documentElement.hasAttribute('data-window-zoom')
      )
        node.pause()
      else node.play().catch(() => {}) // The decoded still is also a valid backdrop.
    }
    sync()
    contrast.addEventListener('change', sync)
    document.addEventListener('visibilitychange', sync)
    window.addEventListener('window-zoom-start', sync)
    window.addEventListener('window-zoom-end', sync)
    const off = window.music.events((name) => {
      if (name === 'window-suspended') sync()
    })
    return () => {
      off()
      contrast.removeEventListener('change', sync)
      node.pause()
      document.removeEventListener('visibilitychange', sync)
      window.removeEventListener('window-zoom-start', sync)
      window.removeEventListener('window-zoom-end', sync)
    }
  }, [media, motion])
  return (
    <div className={preview ? 'localFabric' : 'fabric localFabric'} aria-hidden="true">
      {media.video ? (
        <video key="video" muted playsInline loop preload="auto" ref={ref} onError={fail} />
      ) : (
        <img key="still" ref={ref} alt="" onError={fail} />
      )}
    </div>
  )
}

export function BackgroundChoice({ material, look, motion, solid }) {
  const pick = useRef()
  const session = useRef()
  const [pending, setPending] = useState(null)
  const [open, setOpen] = useState(false)
  const [busy, setBusy] = useState(false)
  const [confirm, ask] = useState(false)
  const [message, report] = useState('')
  const live = useRef(true)
  useEffect(() => {
    live.current = true
    return () => {
      live.current = false
      session.current?.abort()
    }
  }, [])
  async function choose(event) {
    const file = event.target.files[0]
    event.target.value = ''
    if (!file || busy) return
    session.current?.abort()
    session.current = new AbortController()
    const { signal } = session.current
    setBusy(true)
    report('')
    ask(false)
    try {
      const media = await prepareMaterial(file, signal)
      if (!signal.aborted) setPending(media)
    } catch {
      if (!signal.aborted) report('unsupported')
    } finally {
      if (!signal.aborted) setBusy(false)
    }
  }
  async function apply(file) {
    if (busy) return
    setBusy(true)
    report('')
    try {
      await material.apply(file)
      if (!live.current) return
      ask(false)
      setPending(null)
      report(file ? 'savedBackground' : '')
    } catch {
      if (live.current) report('storage')
    } finally {
      if (live.current) setBusy(false)
    }
  }
  const media = pending || material.media
  return (
    <details className="appearanceDetails" onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>{text('background')}</summary>
      <p>{text('backgroundNote')}</p>
      {solid && <p>{text('solidNote')}</p>}
      <input
        ref={pick}
        type="file"
        accept="image/png,image/jpeg,image/webp,video/mp4,video/webm"
        hidden
        onChange={choose}
        aria-label={text('background')}
      />
      {open && media && (
        <div className="materialPreview">
          <BackgroundLayer media={media} preview motion={false} fail={() => report('unsupported')} />
          <span style={materialCaption(media, look.frost)}>
            {Math.max(0.01, media.blob.size / 1048576).toFixed(2)} {text('size')}
            {media.video && !motion && ' · ' + text('paused')}
          </span>
        </div>
      )}
      {confirm && <p>{text('confirm')}</p>}
      <div className="hrow actions" aria-busy={busy}>
        {!confirm && (
          <Button disabled={busy || !material.owner} icon={ImagePlus} onClick={() => pick.current.click()}>
            {media ? text('chooseAnother') : text('choose')}
          </Button>
        )}
        {pending && (
          <Button primary disabled={busy} onClick={() => apply(pending)}>
            {text('save')}
          </Button>
        )}
        {!pending && (material.media || material.missing) && (
          <Button icon={Trash2} disabled={busy} onClick={() => (confirm ? apply(null) : ask(true))}>
            {text(confirm ? 'removeBackground' : 'restore')}
          </Button>
        )}
        {(pending || confirm) && (
          <button
            className="link"
            disabled={busy}
            onClick={() => {
              setPending(null)
              ask(false)
              report('')
            }}
          >
            {text('cancel')}
          </button>
        )}
      </div>
      {(message || material.missing) && <p role="status">{text(message || 'missing')}</p>}
    </details>
  )
}
