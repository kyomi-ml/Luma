import profiles from './profiles.json' with { type: 'json' }
import { filters } from './dsp.mjs'
import { extendedSizes, hasGrid } from './equalizerGrid.mjs'
import { soundOptions } from './soundStage.mjs'
import { finishes } from './turntable.mjs'
const flags =
  'autoplay motion backgroundMotion solid tray slowed normalize adaptiveTransition gapless skipSilence trimLong resume privateMode artMotion tint eco fullscreenSaver batterySaver sounds pauseDisconnect skipUnavailable'.split(
    ' ',
  )
const range = (v, min, max) => typeof v === 'number' && Number.isFinite(v) && v >= min && v <= max
export function preferences(settings, eq) {
  const out = {}
  if (['en', 'ru'].includes(settings.language)) out.language = settings.language
  if (range(settings.glass, 0, 100)) out.glass = settings.glass
  if (['black', 'graphite', 'silver'].includes(settings.silver)) out.silver = settings.silver
  if (typeof settings.vinylFinish === 'string' && Object.hasOwn(finishes, settings.vinylFinish))
    out.vinylFinish = settings.vinylFinish
  if (typeof settings.vinylArtwork === 'boolean') out.vinylArtwork = settings.vinylArtwork
  if (['Обложка', 'Винил', 'Текст'].includes(settings.stage)) out.stage = settings.stage
  for (const k of flags) if (typeof settings[k] === 'boolean') out[k] = settings[k]
  if (['best', 128, 192, 320].includes(settings.quality)) out.quality = settings.quality
  if (['adaptive', 'track', 'album', 'lufs'].includes(settings.replayGain)) out.replayGain = settings.replayGain
  if (['linear', 'equalPower'].includes(settings.fadeCurve)) out.fadeCurve = settings.fadeCurve
  if (['stop', 'library', 'catalog'].includes(settings.localContinuation))
    out.localContinuation = settings.localContinuation
  for (const [k, min, max] of [
    ['fade', 0, 8],
    ['sleepFade', 0, 12],
    ['lufsTarget', -23, -10],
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
  const sound = { gains: eq.gains, bands: eq.bands, ...soundOptions(eq, false) }
  for (const size of extendedSizes) {
    if (!hasGrid(eq, size)) continue
    sound.grids ??= {}
    sound.grids[size] = [...eq.grids[size]]
    if (eq.activeGrid === size) sound.activeGrid = size
  }
  if (Array.isArray(eq.peq)) sound.peq = filters(eq.peq)
  if (eq.peqBypass === true) sound.peqBypass = true
  for (const k of ['auto', 'level', 'orbit', 'limiter']) sound[k] = !!eq[k]
  if (Object.hasOwn(profiles, eq.profile)) sound.profile = eq.profile
  if (
    ['Без эффекта', 'Под водой', 'Волны', 'Lo-Fi', 'Телефон', 'Эхо', 'Хорус', 'Реверберация', 'Высокие частоты'].includes(
      eq.effect,
    )
  )
    sound.effect = eq.effect
  for (const k of ['bass', 'pitch', 'preamp']) sound[k] = range(eq[k], k === 'bass' ? 0 : -12, 12) ? eq[k] : 0
  return { version: 1, settings: out, eq: sound }
}
export const bindNames = {
  prev: 'Предыдущий',
  toggle: 'Играть / пауза',
  next: 'Следующий',
  mute: 'Выключить звук',
  like: 'Поставить или убрать лайк',
  sound: 'Следующий профиль звука',
  back10: 'На 10 секунд назад',
  forward10: 'На 10 секунд вперёд',
}
export const defaultKeys = {
  prev: 'Ctrl+Alt+Left',
  toggle: 'Ctrl+Alt+Space',
  next: 'Ctrl+Alt+Right',
  mute: 'Ctrl+Alt+M',
  like: '',
  sound: '',
  back10: '',
  forward10: '',
}

// Ignore removed commands before checking conflicts or registering global shortcuts.
// A saved partial mapping must not enable an unassigned shortcut on upgrade.
export function activeKeys(saved) {
  if (!saved) return defaultKeys
  return Object.fromEntries(
    Object.keys(bindNames).map(key => [key, typeof saved[key] === 'string' ? saved[key] : '']),
  )
}
