import { useLayoutEffect, useRef, useState } from 'react'
import { Download, RotateCcw, Trash2, Upload, X } from 'lucide-react'
import { call } from './player'
import { Button, IconButton } from './panels'
import { Choice } from './Choice'
import { BackgroundChoice, useMaterial } from './BackgroundChoice'
import { useGraphicsRecovery } from './appearanceStartup'
import { lookText as text } from './appearanceText.mjs'
import {
  appearance,
  densities,
  homePreset,
  importTheme,
  palettes,
  scales,
  themeList,
  themeOf,
} from './appearance.mjs'
import './appearance.css'

export function useAppearance({
  settings,
  profile,
  change,
  layout,
  storeLayout,
  fabricMotion,
  effectiveEco,
}) {
  const [dialog, show] = useState(null)
  const [prior, remember] = useState(null)
  const [offer, setOffer] = useState(false)
  const material = useMaterial(profile, settings, change)
  const custom = !!material.media && !settings.solid && !material.missing
  const recovery = useGraphicsRecovery(fabricMotion && !settings.solid && !custom, change)
  const current = themeOf(settings, layout)
  function open(theme = null) {
    show({
      guided: !theme,
      source: current,
      value: theme || current,
      step: 0,
      layoutMode: 'current',
      trigger: document.activeElement,
    })
  }
  function close() {
    show(null)
    const trigger = dialog?.trigger
    requestAnimationFrame(() => {
      if (trigger?.isConnected) trigger.focus({ preventScroll: true })
    })
  }
  function apply(theme, undo = false) {
    remember(undo ? null : current)
    change(theme.look)
    storeLayout(theme.home)
    setOffer(false)
    close()
  }
  return {
    current,
    dialog,
    open,
    close,
    show,
    apply,
    prior,
    offer,
    setOffer,
    custom,
    material,
    recovery,
    motion: fabricMotion && !effectiveEco,
    visual: dialog?.value.look || current.look,
  }
}

export function AppearanceDialog({ look, children }) {
  const ref = useRef()
  const { dialog: state, show, close } = look
  const { value, step, guided, source, layoutMode } = state
  const choices = step === 0 ? palettes : ['current', 'discover', 'library']
  const active = step === 0 ? value.look.silver : layoutMode
  function select(key) {
    if (!step) show({ ...state, value: { ...value, look: { ...value.look, silver: key } } })
    else show({ ...state, layoutMode: key, value: { ...value, home: homePreset(source.home, key) } })
  }
  function confirm() {
    if (guided && step === 0) show({ ...state, step: 1 })
    else look.apply(value)
  }
  function cancel() {
    if (guided && step === 1) show({ ...state, step: 0 })
    else close()
  }
  function keydown(event) {
    if (!event.target.closest('[role=radio]') || event.metaKey || event.ctrlKey || event.altKey) return
    const move = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key]
    if (move) select(choices[(choices.indexOf(active) + move + choices.length) % choices.length])
    else if (event.key === 'Home') select(choices[0])
    else if (event.key === 'End') select(choices.at(-1))
    else if (event.key === 'Enter' && !event.repeat) confirm()
    else return
    event.preventDefault()
    event.stopPropagation()
  }
  useLayoutEffect(() => {
    const node = ref.current
    node.showModal()
    return () => node.close()
  }, [])
  useLayoutEffect(() => {
    ref.current.querySelector('[aria-checked=true], .appearanceConfirm').focus({ preventScroll: true })
  }, [step, active])
  const title = text(!guided ? 'preview' : step ? 'home' : 'palette')
  return (
    <dialog
      ref={ref}
      className="appearanceDialog"
      aria-labelledby="appearanceTitle"
      onKeyDown={keydown}
      onCancel={(event) => {
        event.preventDefault()
        cancel()
      }}
    >
      <header className="hrow">
        <h2 id="appearanceTitle" className="grow">
          {title}
        </h2>
        {guided && (
          <small aria-live="polite">
            {text('step')} {step + 1} / 2
          </small>
        )}
        <IconButton title={text('close')} icon={X} onClick={close} />
      </header>
      {guided && (
        <div role="radiogroup" aria-label={title} className="appearanceCards">
          {choices.map((key) => (
            <button
              key={key}
              role="radio"
              aria-checked={active === key}
              tabIndex={active === key ? 0 : -1}
              onClick={() => select(key)}
            >
              {!step && <span className={'paletteChip ' + key} />}
              {text(key)}
            </button>
          ))}
        </div>
      )}
      {!guided && <small>{text('previewNote')}</small>}
      <div className="appearanceHome" data-preview-palette={value.look.silver} inert>
        {children}
      </div>
      <div className="hrow actions">
        <button className="link" onClick={cancel}>
          {text(step ? 'previous' : 'cancel')}
        </button>
        <button className="round primary appearanceConfirm" onClick={confirm}>
          {text(guided && !step ? 'next' : 'save')}
        </button>
      </div>
    </dialog>
  )
}

export function AppearanceSettings({ look, settings, change }) {
  const file = useRef()
  const [name, rename] = useState('')
  const [busy, setBusy] = useState(false)
  const [message, report] = useState('')
  const [deleted, undoDelete] = useState(null)
  const saved = themeList(settings.savedLooks)
  const visual = appearance(settings)
  const store = (rows) => change({ savedLooks: rows })
  function save() {
    const clean = name.trim()
    if (!clean || clean.length > 40) return
    if (saved.length >= 12) return report('limit')
    if (saved.some((item) => item.name.toLowerCase() === clean.toLowerCase())) return report('duplicate')
    store([{ name: clean, theme: look.current }, ...saved])
    rename('')
    undoDelete(null)
    report('saved')
  }
  async function write() {
    if (busy) return
    setBusy(true)
    report('')
    try {
      const payload = JSON.stringify(look.current, null, 2)
      if (await call('saveDocument', { kind: 'theme', text: payload })) report('exported')
    } catch {
      report('failed')
    } finally {
      setBusy(false)
    }
  }
  async function read(event) {
    const input = event.target.files[0]
    event.target.value = ''
    if (!input || busy) return
    setBusy(true)
    report('')
    try {
      if (!input.size || input.size > 65536) throw Error()
      const next = importTheme(JSON.parse(await input.text()))
      if (file.current) look.open(next)
    } catch {
      report('invalid')
    } finally {
      setBusy(false)
    }
  }
  return (
    <>
      <label className="field">
        {text('density')}
        <Choice value={visual.density} onChange={(event) => change({ density: event.target.value })}>
          {densities.map((key) => (
            <option key={key} value={key}>
              {text(key)}
            </option>
          ))}
        </Choice>
      </label>
      <label className="field">
        {text('scale')}
        <Choice value={visual.uiScale} onChange={(event) => change({ uiScale: Number(event.target.value) })}>
          {scales.map((scale) => (
            <option key={scale} value={scale}>
              {scale} %
            </option>
          ))}
        </Choice>
      </label>
      {!settings.solid && (
        <details className="appearanceDetails">
          <summary>{text('optical')}</summary>
          {['shimmer', 'grain', 'frost'].map((key) => (
            <label key={key} className="field">
              {text(key)} · {visual[key]} %
              <input
                type="range"
                min="0"
                max="100"
                aria-label={text(key)}
                value={visual[key]}
                onChange={(event) => change({ [key]: event.target.valueAsNumber })}
              />
            </label>
          ))}
        </details>
      )}
      <div className="appearanceLinks hrow actions">
        <Button onClick={() => look.open()}>{text('guide')}</Button>
        {look.prior && (
          <Button icon={RotateCcw} onClick={() => look.apply(look.prior, true)}>
            {text('undo')}
          </Button>
        )}
      </div>
      <details className="appearanceDetails">
        <summary>{text('named')}</summary>
        <form
          className="hrow actions"
          onSubmit={(event) => {
            event.preventDefault()
            save()
          }}
        >
          <input
            className="grow"
            maxLength={40}
            placeholder={text('name')}
            aria-label={text('name')}
            value={name}
            onChange={(event) => rename(event.target.value)}
          />
          <Button type="submit" disabled={!name.trim()}>
            {text('store')}
          </Button>
        </form>
        {saved.map((item) => (
          <div key={item.name} className="hrow savedTheme">
            <button className="grow link" onClick={() => look.open(item.theme)}>
              {item.name}
            </button>
            <IconButton
              icon={Trash2}
              title={text('remove') + ' · ' + item.name}
              onClick={() => {
                undoDelete(item)
                store(saved.filter((other) => other.name !== item.name))
                report('')
              }}
            />
          </div>
        ))}
        {deleted && (
          <button
            className="link"
            onClick={() => {
              store([deleted, ...saved])
              undoDelete(null)
            }}
          >
            {text('cancel')} · {deleted.name}
          </button>
        )}
        <p>{text('exportNote')}</p>
        <input type="file" accept=".json,application/json" hidden ref={file} onChange={read} />
        <div className="hrow actions" aria-busy={busy}>
          <Button icon={Download} disabled={busy} onClick={write}>
            {text('export')}
          </Button>
          <Button icon={Upload} disabled={busy} onClick={() => file.current.click()}>
            {text('import')}
          </Button>
        </div>
        {message && <p role="status">{text(message)}</p>}
      </details>
      <BackgroundChoice material={look.material} look={visual} motion={look.motion} solid={settings.solid} />
    </>
  )
}
