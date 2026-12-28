import { useId, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { Plus, Power, Trash2 } from 'lucide-react'
import { engine } from './player'
import { Button, IconButton } from './panels'
import { eqPlan, filters, maxFilters } from './dsp.mjs'
import { dragPoint, responseAt } from './peq.mjs'
import { soundText as say } from './soundProfiles.mjs'
import { tr, uiLocale } from './uiText.mjs'
import './peq.css'

const knobs = [
  ['hz', 'Частота', 20, 20000, 1, 'Гц'],
  ['db', 'Усиление', -12, 12, 0.1, 'дБ'],
  ['q', 'Добротность Q', 0.1, 12, 0.1, ''],
]
const fmt = (n) => n.toLocaleString(uiLocale(), { maximumFractionDigits: 2, useGrouping: false })
const signed = (n) => (n > 0 ? '+' : '') + fmt(n)

function Control({ knob, value, index, set }) {
  const [key, title, min, max, step, unit] = knob
  const label = tr(title) + tr(' · полоса ') + (index + 1)
  const [draft, edit] = useState(null)
  const field = useId()
  const number = Number(draft?.trim().replace(',', '.'))
  const valid =
    draft == null ||
    (/^-?(?:\d+(?:[.,]\d+)?|[.,]\d+)$/.test(draft.trim()) &&
      number >= min &&
      number <= max &&
      Number.isInteger(number * (step === 1 ? 1 : 10)))
  const commit = () => {
    if (draft != null && valid && number !== value) set(key, number)
    edit(null)
  }
  return (
    <div className="peqControl">
      <label htmlFor={field}>{tr(title)}</label>
      <input
        type="range"
        id={field}
        aria-label={label}
        min={min}
        max={max}
        step={step}
        value={value}
        aria-valuetext={fmt(value) + ' ' + tr(unit)}
        style={{ '--fill': ((value - min) / (max - min)) * 100 + '%' }}
        onChange={(e) => set(key, +e.target.value)}
      />
      <div className="peqValue">
        <input
          type="text"
          inputMode={step === 1 ? 'numeric' : 'decimal'}
          maxLength={10}
          aria-label={label + ' · ' + tr('Точное значение')}
          aria-invalid={!valid}
          aria-describedby={valid ? undefined : field + '-bounds'}
          value={draft ?? fmt(value)}
          onFocus={(e) => e.target.select()}
          onBlur={commit}
          onChange={(e) => edit(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === 'Escape') {
              e.preventDefault()
              e.stopPropagation()
              if (e.key === 'Escape') edit(null)
              else if (valid) e.target.blur()
            }
          }}
        />
        {unit && <span>{tr(unit)}</span>}
      </div>
      {!valid && (
        <small id={field + '-bounds'} role="alert">
          {fmt(min)} … {fmt(max)} {tr(unit)} · Δ {fmt(step)}
        </small>
      )}
    </div>
  )
}

function Response({ plan, rate, rows, selected, select, update, bypass }) {
  const drag = useRef(null)
  const [lockedBound, lock] = useState(null)
  const curve = useMemo(() => {
    const limit = Math.min(20000, rate / 2)
    const span = Math.log(limit / 20)
    const x = (f) => (100 * Math.log(f / 20)) / span
    const points = Array.from({ length: 241 }, (_, i) => 20 * Math.exp((i / 240) * span))
    points.push(...plan.bands.map((band) => band.hz))
    const heights = points.sort((a, b) => a - b).map((hz) => [hz, responseAt(plan.peq, rate, hz)])
    const bound = lockedBound ?? Math.max(12, 6 * Math.ceil(Math.max(...heights.map(([, db]) => Math.abs(db))) / 6))
    const y = (db) => 50 - (db * 50) / bound
    const path = heights.map(([hz, db]) => x(hz).toFixed(3) + ',' + y(db).toFixed(3)).join(' ')
    return { x, y, limit, bound, path }
  }, [plan, rate, lockedBound])
  function start(e, index) {
    if (e.button !== 0 || !e.isPrimary || drag.current) return
    const node = e.currentTarget
    const rect = node.parentElement.getBoundingClientRect()
    const point = node.getBoundingClientRect()
    const others = rows.filter((row, i) => row.enabled !== false && row.hz < rate / 2 && i !== index)
    drag.current = {
      id: e.pointerId, index, rect, others, original: rows[index],
      dx: e.clientX - point.left - point.width / 2,
      dy: e.clientY - point.top - point.height / 2,
    }
    node.setPointerCapture(e.pointerId)
    select(index)
    lock(curve.bound)
  }
  function move(e) {
    const d = drag.current
    if (d?.id !== e.pointerId) return
    const x = (e.clientX - d.dx - d.rect.left) / d.rect.width
    const y = (e.clientY - d.dy - d.rect.top) / d.rect.height
    const next = dragPoint(x, y, curve.bound, rate, d.others)
    if (next.hz !== rows[d.index].hz || next.db !== rows[d.index].db) update(d.index, next)
  }
  function release(e) {
    if (drag.current?.id !== e.pointerId) return
    drag.current = null
    lock(null)
  }
  function key(e, i) {
    const { hz, db } = rows[i]
    const step = e.shiftKey ? 10 : 1
    if (e.key === 'Escape' && drag.current) {
      const { id, original } = drag.current
      update(i, original)
      e.currentTarget.releasePointerCapture(id)
    } else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      const value = hz + (e.key === 'ArrowRight' ? step : -step)
      update(i, { hz: Math.max(20, Math.min(20000, Math.ceil(rate / 2) - 1, value)) })
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      const value = Math.round(db * 10) + (e.key === 'ArrowUp' ? step : -step)
      update(i, { db: Math.min(12, Math.max(-12, value / 10)) })
    } else if (e.key === 'Home') update(i, { db: 0 })
    else return
    e.preventDefault()
    e.stopPropagation()
  }
  const help = say('Тяните точку или нажимайте стрелки. Двойной щелчок сбрасывает усиление.',
    'Drag or use arrow keys. Double-click to reset gain.')
  return (
    <div className="peqResponse">
      <div className="peqPlot">
        <svg viewBox="0 0 100 100" preserveAspectRatio="none" role="img"
          aria-label={tr('Кривая PEQ до предусиления') + ' · ' + plan.peq.length + ' · ' + fmt(rate / 1000) + tr(' кГц')}>
          <path className="peqGrid" d="M0 0 H100 M0 25 H100 M0 50 H100 M0 75 H100 M0 100 H100" />
          {[100, 1000, 10000].map(
            (hz) =>
              hz < curve.limit && (
                <line key={hz} className="peqGrid" x1={curve.x(hz)} x2={curve.x(hz)} y2="100" />
              ),
          )}
          <polygon className="peqFill" points={'0,50 ' + curve.path + ' 100,50'} />
          <polyline className="peqLine" points={curve.path} />
        </svg>
        <span className="peqTop">+{curve.bound}</span>
        <span className="peqBottom">−{curve.bound}</span>
        {!bypass && rows.map(({ hz, db, enabled }, i) => enabled !== false && hz < rate / 2 && (
          <button type="button" className="peqHandle" key={i} title={help} aria-pressed={i === selected}
            aria-label={tr('Полоса ') + (i + 1) + ' · ' + fmt(hz) + tr(' Гц') + ' · ' + signed(db) + tr(' дБ')}
            aria-description={help}
            onFocus={() => select(i)} onClick={() => select(i)} onKeyDown={(e) => key(e, i)}
            onPointerDown={(e) => start(e, i)} onPointerMove={move}
            onPointerUp={release} onPointerCancel={release} onLostPointerCapture={release}
            onDoubleClick={() => update(i, { db: 0 })}
            style={{ left: curve.x(hz) + '%', top: curve.y(responseAt(plan.peq, rate, hz)) + '%' }}
          />
        ))}
        {[20, 100, 1000, curve.limit].map((hz) => (
          <span key={hz} className="peqTick" style={{ left: curve.x(hz) + '%' }}>
            {hz < 1000 ? hz : fmt(hz / 1000) + 'k'}
          </span>
        ))}
      </div>
    </div>
  )
}

export function ParametricEQ({ eq, change }) {
  const [selected, select] = useState(0)
  const [open, show] = useState(false)
  const editor = useRef()
  const focusAfterResize = useRef(false)
  const rows = useMemo(() => filters(eq.peq), [eq.peq])
  const index = Math.min(selected, Math.max(0, rows.length - 1))
  const current = rows[index]
  const update = (target, patch) =>
    change({ peq: filters(rows.map((row, i) => (i === target ? { ...row, ...patch } : row))) })
  const set = (key, value) => update(index, { [key]: value })
  const nextHz = [1000, 120, 4000, 60, 350, 10000].find((hz) => !rows.some((row) => row.hz === hz))
  const rate = engine.diagnostics()?.rate || 48000
  const plan = useMemo(() => eqPlan(eq, rate), [eq, rate])
  // Focus the new selection in this commit, before the next pointer or key event.
  useLayoutEffect(() => {
    if (!focusAfterResize.current) return
    focusAfterResize.current = false
    const target = rows.length ? '.peqBands [aria-pressed=true]' : '.peqBands button'
    editor.current?.querySelector(target)?.focus()
  }, [rows.length])
  function resize(next, pick) {
    focusAfterResize.current = true
    select(pick)
    change({ peq: next, peqBypass: next.length ? !!eq.peqBypass : false })
  }
  return (
    <details className="parametricEQ" ref={editor} onToggle={(e) => show(e.currentTarget.open)}>
      <summary>
        {tr('Параметрический эквалайзер · ')}
        {rows.length}
        {tr(' из ')}
        {maxFilters}
      </summary>
      {open && (
        <>
          {current && (
            <>
              <div className="peqHeader">
                <span>
                  {tr('Предусиление EQ')}{' '}
                  <b>
                    {signed(plan.preamp)}
                    {tr(' дБ')}
                  </b>
                </span>
                <Button onClick={() => change({ peqBypass: !eq.peqBypass })}>
                  {eq.peqBypass ? tr('Вернуть PEQ') : tr('Без PEQ')}
                </Button>
              </div>
              <Response {...{ plan, rate, rows, update, select }} selected={index} bypass={eq.peqBypass} />
            </>
          )}
          <div className="peqBands">
            {rows.map((row, i) => (
              <button
                type="button"
                key={i}
                aria-pressed={i === index}
                onClick={() => select(i)}
                aria-label={
                  tr('Полоса ') +
                  (i + 1) +
                  ' · ' +
                  fmt(row.hz) +
                  tr(' Гц') +
                  ' · ' +
                  (row.enabled === false ? tr('Выключена') : signed(row.db) + tr(' дБ'))
                }
              >
                {row.enabled === false && <Power aria-hidden="true" />} {fmt(row.hz)}
                {tr(' Гц')}
              </button>
            ))}
            {rows.length < maxFilters && (
              <Button icon={Plus} onClick={() => resize([...rows, { hz: nextHz, db: 0, q: 1 }], rows.length)}>
                {tr('Добавить полосу')}
              </Button>
            )}
          </div>
          {current && (
            <fieldset key={index}>
              <legend>
                {tr('Полоса ')}
                {index + 1}
              </legend>
              {knobs.map((knob) => (
                <Control key={knob[0]} knob={knob} index={index} value={current[knob[0]]} set={set} />
              ))}
              <div className="peqActions">
                <button
                  type="button"
                  role="switch"
                  aria-checked={current.enabled !== false}
                  onClick={() => set('enabled', current.enabled === false)}
                >
                  <Power aria-hidden="true" /> {current.enabled === false ? tr('Выключена') : tr('Включена')}
                </button>
                <IconButton
                  title={tr('Убрать полосу ') + (index + 1)}
                  icon={Trash2}
                  onClick={() =>
                    resize(
                      rows.filter((_, n) => n !== index),
                      Math.max(0, index - 1),
                    )
                  }
                />
              </div>
              {current.hz >= rate / 2 && (
                <small role="status">{tr('Частота выше доступного диапазона. Эта полоса пропущена.')}</small>
              )}
            </fieldset>
          )}
          {current && plan.preamp > plan.recommended && (
            <div className="peqWarning" role="status">
              {tr('Предусиление выше рекомендованного. Возможны искажения.')}
              <button type="button" className="link" onClick={() => change({ auto: true })}>
                {tr('Включить автоматическое предусиление')} · {signed(plan.recommended)}
                {tr(' дБ')}
              </button>
            </div>
          )}
          <small>
            {current
              ? tr('Высокая добротность Q сужает полосу. При сравнении предусиление не меняется.')
              : tr('Настройте частоту, усиление и ширину полосы.')}
          </small>
        </>
      )}
    </details>
  )
}
