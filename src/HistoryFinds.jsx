import { useMemo, useState } from 'react'
import { historyFinds } from './discoveryPlan.mjs'
import './discovery.css'
import { uiLocale } from './uiText.mjs'
import { Choice } from './Choice'
import { Switch } from './panels'

export function HistoryFinds({ p, favorites, settings, Cover }) {
  const [mode, setMode] = useState('missed')
  const [one, setOne] = useState(true)
  const [open, setOpen] = useState(false)
  const en = uiLocale() === 'en-US'
  const [shown, show] = useState(6)
  const rows = useMemo(
    () => (open && !settings.privateMode ? historyFinds(p.history, p.journal, favorites, mode, one) : []),
    [open, p.history, p.journal, favorites, settings.privateMode, mode, one],
  )
  if (!p.history.length || settings.privateMode) return null
  const title = en ? 'Rediscover' : 'Находки из истории'
  return (
    <details className="historyFinds" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>{title}</summary>
      <div className="hrow">
        <Choice
          aria-label={title}
          value={mode}
          onChange={(e) => {
            show(6)
            setMode(e.target.value)
          }}
        >
          <option value="missed">{en ? 'Played 3+ times, not liked' : 'От 3 запусков без лайка'}</option>
          <option value="forgotten">{en ? 'Last heard over 30 days ago' : 'Не слушал больше 30 дней'}</option>
          <option value="long">{en ? 'Mixes over 10 min' : 'Миксы от 10 минут'}</option>
        </Choice>
        <Switch value={one} onChange={setOne} label={en ? 'One per artist' : 'По одной на артиста'} />
      </div>
      {!rows.length && <small>{en ? 'No matching plays yet' : 'Пока нет подходящих записей'}</small>}
      {rows.slice(0, shown).map((t, i) => (
        <button key={t.id} className="hrow" onClick={() => p.play(rows, i)}>
          <Cover item={t} />
          <div className="names grow">
            <strong>{t.title}</strong>
            <small>{t.artist}</small>
          </div>
        </button>
      ))}
      {rows.length > shown && (
        <button className="link" onClick={() => show(shown + 12)}>
          {en ? 'Show more' : 'Показать ещё'}
        </button>
      )}
    </details>
  )
}
