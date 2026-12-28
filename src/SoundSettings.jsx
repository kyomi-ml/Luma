import { Choice } from './Choice'
import { Switch } from './panels'
import { tr, uiLocale } from './uiText.mjs'
import { albumEdgeKey, keepsAlbumEdges } from './soundPlan.mjs'
import { SoundSlider } from './SoundControls'
import { soundText as say } from './soundProfiles.mjs'

const fmt = (v, digits = 1) => v.toLocaleString(uiLocale(), { maximumFractionDigits: digits })
const db = (v) => (v > 0 ? fmt(20 * Math.log10(v)) : '−∞') + ' dBFS'

function LevelReadout({ info }) {
  if (!info || !Number.isFinite(info.interPeak)) return null
  return (
    <details className="soundFold levelReadout">
      <summary>{say('Измерение громкости', 'Loudness measurement')}
        {Number.isFinite(info.lufs) ? ' · ' + fmt(info.lufs) + ' LUFS' : ' · —'}</summary>
      <small>{say('Пик отсчётов', 'Sample peak')} · {db(info.samplePeak)}</small>
      <small>{say('Межсэмпловый пик, оценка', 'Estimated inter-sample peak')} · {db(info.interPeak)}</small>
      <small>{say('Частота анализа', 'Analysis rate')} · {fmt(info.rate / 1000, 3)} {tr('кГц')}</small>
      <small>{say('Оценка до эффектов по декодированному сигналу. Между отсчётами используется кубическая интерполяция.',
        'Measured before effects on decoded audio. Inter-sample peaks use cubic interpolation.')}</small>
    </details>
  )
}

export function LoudnessSettings({ settings, analysis, change }) {
  return (
    <>
      <SoundSlider label={say('Целевая громкость', 'Target loudness')} value={settings.lufsTarget ?? -16}
        min={-23} max={-10} step={1} unit={(value) => value + ' LUFS'}
        set={(lufsTarget) => change({ lufsTarget })} />
      <p>{say('Локальные записи измеряются автоматически. До получения результата действует адаптивный режим. Усиление ограничено 6 дБ и запасом 1 дБ по оценке пика.',
        'Local recordings are measured automatically. Adaptive gain remains active until a result is available. Gain is limited to 6 dB with 1 dB of estimated peak headroom.')}</p>
      <LevelReadout info={analysis.info} />
    </>
  )
}

export function PlaybackOptions({ settings, change }) {
  return (
    <details className="soundFold transitionOptions">
      <summary>{say('Кривая перехода и таймер сна', 'Crossfade curve and sleep timer')}</summary>
      <label className="field">{say('Обычный переход', 'Standard crossfade')}
        <Choice value={settings.fadeCurve || 'linear'} onChange={(e) => change({ fadeCurve: e.target.value })}>
          <option value="linear">{say('Линейный', 'Linear')}</option>
          <option value="equalPower">{say('Равномощный', 'Equal power')}</option>
        </Choice>
      </label>
      {settings.adaptiveTransition && <small>{say('Адаптивные переходы всегда используют равномощную кривую.',
        'Adaptive transitions always use equal power.')}</small>}
      <SoundSlider label={say('Затухание перед сном', 'Sleep fade')} value={settings.sleepFade ?? 5}
        min={0} max={12} step={1}
        unit={(n) => n ? n + say(' с', ' s') : say('Выкл.', 'Off')}
        set={(sleepFade) => change({ sleepFade })} />
    </details>
  )
}

export function PreserveAlbum({ p, settings, change }) {
  const id = albumEdgeKey(p.active)
  if (!id || (!settings.skipSilence && !settings.trimLong)) return null
  const albums = Array.isArray(settings.keepAlbumEdges) ? settings.keepAlbumEdges : []
  return (
    <Switch label={say('Сохранить паузы альбома', 'Preserve album pauses') +
      (p.active.album ? ' · ' + p.active.album : '')}
      value={keepsAlbumEdges(p.active, settings)}
      onChange={(keep) => change({ keepAlbumEdges: keep
        ? [...new Set([...albums, id])]
        : albums.filter((entry) => entry !== id) })} />
  )
}
