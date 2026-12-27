import profiles from './profiles.json' with { type: 'json' }
import { filters } from './dsp.mjs'
import { finishes } from './turntable.mjs'
const flags =
  'originals autoplay motion solid tray slowed normalize adaptiveTransition autoDJ gapless skipSilence trimLong resume privateMode artMotion tint eco sounds waveform pauseDisconnect'.split(
    ' ',
  )
const range = (v, min, max) => typeof v === 'number' && Number.isFinite(v) && v >= min && v <= max
export function preferences(settings, eq, center) {
  const out = {}
  if (['en', 'ru'].includes(settings.language)) out.language = settings.language
  if (range(settings.glass, 0, 100)) out.glass = settings.glass
  if (['black', 'graphite', 'silver'].includes(settings.silver)) out.silver = settings.silver
  if (typeof settings.vinylFinish === 'string' && Object.hasOwn(finishes, settings.vinylFinish))
    out.vinylFinish = settings.vinylFinish
  if (typeof settings.vinylArtwork === 'boolean') out.vinylArtwork = settings.vinylArtwork
  if (['Обложка', 'Винил', 'Текст', 'Спектр', 'Караоке'].includes(settings.stage)) out.stage = settings.stage
  for (const k of flags) if (typeof settings[k] === 'boolean') out[k] = settings[k]
  if (['best', 128, 192, 320].includes(settings.quality)) out.quality = settings.quality
  if (['adaptive', 'track', 'album'].includes(settings.replayGain)) out.replayGain = settings.replayGain
  if (['stop', 'library', 'catalog'].includes(settings.localContinuation))
    out.localContinuation = settings.localContinuation
  if (['Все', 'На устройстве', 'Яндекс'].includes(settings.searchSource))
    out.searchSource = settings.searchSource
  for (const [k, min, max] of [
    ['fade', 0, 8],
    ['rate', 0.5, 2],
    ['soundVolume', 0, 1],
    ['noRepeat', 0, 365],
  ])
    if (range(settings[k], min, max)) out[k] = settings[k]
  if (
    !Array.isArray(eq?.gains) ||
    eq.gains.length !== 12 ||
    !eq.gains.every((v) => range(v, -12, 12)) ||
    ![6, 12].includes(eq.bands)
  )
    throw Error('Проверьте файл настроек')
  const sound = { gains: eq.gains, bands: eq.bands }
  if (Array.isArray(eq.peq)) sound.peq = filters(eq.peq)
  if (eq.peqBypass === true) sound.peqBypass = true
  for (const k of ['auto', 'level', 'orbit', 'limiter']) sound[k] = !!eq[k]
  if (Object.hasOwn(profiles, eq.profile)) sound.profile = eq.profile
  if (
    ['Без эффекта', 'Под водой', 'Волны', 'Lo-Fi', 'Телефон', 'Эхо', 'Хорус', 'Реверберация'].includes(
      eq.effect,
    )
  )
    sound.effect = eq.effect
  for (const k of ['bass', 'pitch', 'preamp']) sound[k] = range(eq[k], k === 'bass' ? 0 : -12, 12) ? eq[k] : 0
  return { version: 1, settings: out, eq: sound, center: range(center, -100, 100) ? center : 0 }
}
export const bindNames = {
  prev: 'Предыдущий',
  toggle: 'Играть / пауза',
  next: 'Следующий',
  mute: 'Выключить звук',
  mini: 'Мини-плеер',
}
export const defaultKeys = {
  prev: 'Ctrl+Alt+Left',
  toggle: 'Ctrl+Alt+Space',
  next: 'Ctrl+Alt+Right',
  mute: 'Ctrl+Alt+M',
  mini: 'Ctrl+Alt+P',
}
