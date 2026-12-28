import { useRef, useState } from 'react'
import { Button, Switch } from './panels'
import { Choice } from './Choice'
import { clock, engine } from './player'
import { apoChange, maxApoBytes, parseApo } from './apo.mjs'
import { eqPlan, maxFilters } from './dsp.mjs'
import { chooseGrid, graphic, graphicChange } from './equalizerGrid.mjs'
import { soundText as say, profileTitle } from './soundProfiles.mjs'
import { soundOptions, rooms } from './soundStage.mjs'
import { tr, uiLocale } from './uiText.mjs'
import './soundControls.css'

const fmt = (v) => v.toLocaleString(uiLocale(), { maximumFractionDigits: 2, useGrouping: false })
const db = (v) => (v > 0 ? '+' : '') + fmt(v) + tr(' дБ')
const pct = (v) => Math.round(v * 100) + ' %'
export const effectLabel = (key) => key === 'Высокие частоты' ? say('Высокие частоты', 'Treble boost') : tr(key)

export function GridChoice({ eq, change }) {
  return (
    <Choice value={graphic(eq).size} aria-label={tr('Полосы')} onChange={(e) => change(chooseGrid(eq, +e.target.value))}>
      <option value="6">{tr('6 полос')}</option>
      <option value="12">{tr('12 полос')}</option>
      <optgroup label={say('Расширенные', 'Advanced')}>
        <option value="10">{say('10 полос', '10 bands')}</option>
        <option value="15">{say('15 полос', '15 bands')}</option>
        <option value="31">{say('31 полоса', '31 bands')}</option>
      </optgroup>
    </Choice>
  )
}

export function GraphicBands({ eq, change }) {
  const { hz, gains, size } = graphic(eq)
  const limit = (engine.diagnostics()?.rate ?? 48000) / 2
  return (
    <div className="bands soundBands" data-count={size}>
      {hz.map((f, i) => (
        <label key={f} title={fmt(f) + tr(' Гц') + ' · ' + db(gains[i])}>
          {(gains[i] > 0 ? '+' : '') + fmt(gains[i])}
          <input type="range" min="-12" max="12" value={gains[i]} disabled={f >= limit}
            aria-label={fmt(f) + tr(' Гц')} aria-valuetext={db(gains[i])}
            onDoubleClick={() => change(graphicChange(eq, i, 0))}
            onChange={(e) => change(graphicChange(eq, i, +e.target.value))} />
          {f >= 1000 ? fmt(f / 1000) + 'k' : fmt(f)}
        </label>
      ))}
    </div>
  )
}

export function Headroom({ eq, change }) {
  const plan = eqPlan(eq, engine.diagnostics()?.rate || 48000)
  const warn = plan.preamp > plan.recommended
  if (!warn && !plan.bass && eq.effect !== 'Высокие частоты') return null
  return (
    <div className="soundMargin">
      <small>{say('Предусиление', 'Preamp')} · {db(plan.preamp)} {warn && say('· Возможны искажения', '· Distortion possible')}</small>
      {warn && <button className="link" onClick={() => change({ auto: true })}>
        {say('Включить авто', 'Enable auto')} · {db(plan.recommended)}
      </button>}
    </div>
  )
}

export function SoundSlider({ label, value, min = 0, max = 1, step = 0.01, unit = pct, set, disabled = false }) {
  return (
    <label className="field soundSlider">
      <span>{label} · <b>{unit(value)}</b></span>
      <input type="range" aria-label={label} aria-valuetext={unit(value)}
        min={min} max={max} step={step} disabled={disabled} value={value}
        style={{ '--fill': (100 * (value - min) / (max - min)) + '%' }}
        onChange={(e) => set(+e.target.value)} />
    </label>
  )
}

export function EffectDepth({ eq, change }) {
  const options = soundOptions(eq)
  if (eq.effect === 'Реверберация') return (
    <>
      <SoundSlider label={say('Уровень реверберации', 'Reverb send')} value={options.wet} set={(wet) => change({ wet })} />
      <label className="field">{say('Помещение', 'Room size')}
        <Choice value={options.room} onChange={(event) => change({ room: +event.target.value })}>
          {rooms.map((room, i) => <option key={room} value={room}>
            {[say('Комната', 'Room'), say('Студия', 'Studio'), say('Зал', 'Hall')][i]}
          </option>)}
        </Choice>
      </label>
    </>
  )
  if (eq.effect === 'Lo-Fi') return (
    <SoundSlider label={say('Глубина Lo-Fi', 'Lo-Fi intensity')} value={options.lofi} set={(lofi) => change({ lofi })} />
  )
  if (eq.effect === 'Высокие частоты') return (
    <SoundSlider label={say('Усиление высоких', 'Treble gain')} value={options.treble}
      max={12} step={0.5} unit={db} set={(treble) => change({ treble })} />
  )
  return null
}

export function StereoControls({ eq, change, p }) {
  const { balance, mono, width } = soundOptions(eq)
  const side = (v) => v === 0 ? say('Центр', 'Centre') :
    (v < 0 ? say('Л', 'L') : say('П', 'R')) + ' ' + pct(Math.abs(v))
  return (
    <details className="soundFold">
      <summary>{say('Баланс и стерео', 'Balance and stereo')}</summary>
      <SoundSlider label={say('Баланс', 'Balance')} value={balance} min={-1} unit={side}
        set={(v) => change({ balance: v })} />
      <Switch label={say('Свести в моно', 'Fold to mono')} value={mono} onChange={(v) => change({ mono: v })} />
      <SoundSlider label={say('Ширина стерео', 'Stereo width')} value={width} max={2} disabled={mono}
        set={(v) => change({ width: v })} />
      <div className="soundActions">
        <button className="link" onClick={() => change({ balance: 0, width: 1, mono: false })}>
          {say('Вернуть обычное стерео', 'Restore standard stereo')}
        </button>
      </div>
      {p.specific && <small>{say('Изменения относятся только к этой записи.', 'Changes apply only to this track.')}</small>}
      {!p.specific && p.device?.id && p.profile === undefined && (
        <Button onClick={() => p.rememberOutput(true)}>{say('Запомнить звук и громкость для выхода', 'Remember sound and volume for output')}</Button>
      )}
      {!p.specific && p.profile !== undefined && <small>{say('Для выхода', 'Output')} · {p.device?.name}</small>}
    </details>
  )
}

export function ProfileControls({ p }) {
  const [name, rename] = useState('')
  const [selected, select] = useState('')
  const [confirm, ask] = useState(false)
  const [mark, setMark] = useState(null)
  const entries = p.soundProfiles || []
  const current = entries.find((entry) => entry.id === selected) ?? entries[0]
  const at = p.loop?.a ?? (mark?.playId === p.playId ? mark.at : null)
  function apply() {
    if (!p.applySoundProfile(current.id)) return
    if (p.duration && !p.loading) {
      const start = p.loop?.a ?? p.playbackTime()
      setMark({ at: start, playId: p.playId })
      if (p.loop?.a != null) p.seek(start)
    }
  }
  function swap() {
    if (p.undoSoundProfile() && at != null && p.duration && !p.loading) p.seek(at)
  }
  function save() {
    const id = p.saveSoundProfile(name)
    if (!id) return
    select(id)
    ask(false)
    rename('')
  }
  return (
    <details className="soundFold soundProfiles">
      <summary>{say('Профили звука', 'Sound profiles')}{entries.length ? ' · ' + entries.length : ''}</summary>
      <div className="soundActions">
        <input type="text" maxLength={48} aria-label={say('Имя профиля звука', 'Sound profile name')}
          placeholder={say('Например, для работы', 'For example, Focus')} value={name}
          onChange={(e) => rename(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !p.direct && profileTitle(name)) {
              e.preventDefault()
              save()
            }
          }} />
        <Button onClick={save} disabled={!profileTitle(name) || !!p.direct}>{say('Сохранить звук', 'Save sound')}</Button>
      </div>
      {current && <>
        <label className="field">{say('Мой профиль', 'My profile')}
          <Choice value={current.id} onChange={(e) => { select(e.target.value); ask(false) }}>
            {entries.map((v) => <option key={v.id} value={v.id}>{v.name}</option>)}
          </Choice>
        </label>
        <div className="soundActions">
          <Button onClick={apply} disabled={!!p.direct}>{say('Применить', 'Apply')}</Button>
          {p.canUndoSoundProfile && <Button onClick={swap}>
            {at == null ? say('Вернуть предыдущий', 'Swap with previous') : 'A/B · ' + clock(at)}
          </Button>}
          {p.device?.id && <Button disabled={!!p.direct} onClick={() => p.assignSoundProfile(current.id)}>
            {say('Назначить выходу', 'Assign to output')}
          </Button>}
          {confirm ? <>
            <Button onClick={() => { p.removeSoundProfile(current.id); ask(false) }}>
              {say('Подтвердить удаление', 'Confirm removal')}
            </Button>
            <button className="link" onClick={() => ask(false)}>{say('Отмена', 'Cancel')}</button>
          </> : <button className="link" onClick={() => ask(true)}>{say('Удалить профиль', 'Remove profile')}</button>}
        </div>
        <small>{say('A/B переключает два набора с той же позиции. Если отмечена точка A, сравнение начнётся с неё.',
          'A/B switches between two settings from the same position. An existing A marker takes priority.')}</small>
        {p.device?.name && <small>{say('Текущий выход', 'Current output')} · {p.device.name}</small>}
      </>}
    </details>
  )
}

export function ApoControls({ change }) {
  const [preview, show] = useState(null)
  const [selected, select] = useState([])
  const [message, status] = useState('')
  const serial = useRef(0)
  const fileInput = useRef()
  async function load(e) {
    const file = e.target.files[0]
    if (!file) return
    const id = ++serial.current
    e.target.value = ''
    show(null)
    status('')
    try {
      if (file.size > maxApoBytes) throw Error()
      const bytes = new Uint8Array(await file.arrayBuffer())
      const encoding = bytes[0] === 255 && bytes[1] === 254 ? 'utf-16le'
        : bytes[0] === 254 && bytes[1] === 255 ? 'utf-16be' : 'utf-8'
      const data = parseApo(new TextDecoder(encoding, { fatal: true }).decode(bytes))
      if (serial.current !== id) return
      show(data)
      select(data.accepted.slice(0, maxFilters).map((v) => v.line))
    } catch {
      if (serial.current === id)
        status(say('Проверьте кодировку, размер и наличие Preamp или включённых фильтров PK.',
          'Check the encoding, file size and any Preamp or enabled PK entries.'))
    }
  }
  function apply() {
    change(apoChange(preview, selected))
    show(null)
    status(say('Настройки APO применены', 'APO settings applied'))
  }
  return (
    <details className="soundFold soundApo">
      <summary>{say('Импорт Equalizer APO', 'Import Equalizer APO')}</summary>
      <small>{say('TXT или CFG в UTF-8/16. До 64 КиБ и 256 строк. Поддерживаются Preamp и включённые фильтры PK.',
        'UTF-8/16 TXT or CFG files up to 64 KiB and 256 lines. Supports Preamp and enabled PK filters.')}</small>
      <input ref={fileInput} hidden type="file" accept=".txt,.cfg,.apo" onChange={load} />
      <div className="soundActions">
        <Button onClick={() => fileInput.current.click()}>{preview ? say('Выбрать другой файл', 'Choose another file')
          : say('Выбрать файл APO', 'Choose APO file')}</Button>
      </div>
      {message && <small role="status">{message}</small>}
      {preview && <>
        {preview.preamp !== null && <small>{tr('Предусиление EQ')} · {db(preview.preamp)}</small>}
        {preview.accepted.length > 0 && <>
          <small>{say('Выберите до 6 полос для замены текущих PEQ.', 'Select up to 6 bands to replace the current PEQ.')}
            {' '}{selected.length} / {maxFilters}</small>
          <div className="apoList">
            {preview.accepted.map(({ line, hz, db: value, q }) => (
              <label key={line}>
                <input type="checkbox" checked={selected.includes(line)}
                  disabled={!selected.includes(line) && selected.length >= maxFilters}
                  onChange={(e) => select(e.target.checked ? [...selected, line] : selected.filter((n) => n !== line))} />
                <span>#{line} · {fmt(hz)} {tr('Гц')} · {db(value)} · Q {fmt(q)}</span>
              </label>
            ))}
          </div>
        </>}
        {preview.off > 0 && <small>{say('Отключено', 'Disabled')} · {preview.off}</small>}
        {!!preview.unsupported.length && <small>{say('Пропущенные строки', 'Skipped lines')} · {preview.unsupported
          .map(({ line, type }) => '#' + line + ' ' + type).join(', ')}</small>}
        <div className="soundActions">
          <Button onClick={apply} disabled={!selected.length && preview.preamp === null}>
            {say('Применить APO', 'Apply APO')}
          </Button>
          <button className="link" onClick={() => show(null)}>{say('Отмена', 'Cancel')}</button>
        </div>
      </>}
    </details>
  )
}
