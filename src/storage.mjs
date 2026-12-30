import { migrateLibrary } from './migrate.mjs'
import { startup } from './performanceMeasure.mjs'

const arrays = 'queue files history likes lists folders rules journal news'.split(' ')
const objects = 'settings choices edits albumEdits following counts eq trackEq'.split(' ')
const keys = [
  ...arrays,
  ...objects,
  'volume',
  'beforeMute',
  'center',
  'repeat',
  'shuffle',
  'position',
  'resume',
]

// Pre-0.5 migrations may rewrite several keys. Only run them against a working copy.
export function legacyState(source) {
  const snapshot = new Map()
  for (const key of [...keys, 'service']) {
    const raw = source.getItem(key)
    if (raw != null) snapshot.set(key, raw)
  }
  if (
    migrateLibrary({
      getItem: (key) => snapshot.get(key) ?? null,
      setItem: (key, value) => snapshot.set(key, value),
      removeItem: (key) => snapshot.delete(key),
    }) === false
  )
    throw Error('Не удалось прочитать старый профиль. Исходные данные сохранены.')
  const state = {}
  for (const key of keys) {
    if (!snapshot.has(key)) continue
    try {
      const value = JSON.parse(snapshot.get(key))
      if (value == null) continue
      if (arrays.includes(key) && !Array.isArray(value)) throw Error()
      if (key === 'lists' && value.some((list) => !list || typeof list !== 'object' || Array.isArray(list)))
        throw Error()
      if (objects.includes(key) && (typeof value !== 'object' || Array.isArray(value))) throw Error()
      state[key] = value
    } catch {
      throw Error('Повреждены данные «' + key + '». Исходный профиль не изменён.')
    }
  }
  let warning = ''
  for (const key of ['volume', 'beforeMute']) {
    if (key in state && !(typeof state[key] === 'number' && state[key] >= 0 && state[key] <= 1))
      throw Error('Проверьте громкость в старом профиле. Данные не изменены.')
  }
  for (const eq of [...(state.eq ? [state.eq] : []), ...Object.values(state.trackEq || {})]) {
    if (
      ![6, 12].includes(eq?.bands) ||
      !Array.isArray(eq.gains) ||
      eq.gains.length !== 12 ||
      !eq.gains.every((v) => Number.isFinite(v) && Math.abs(v) <= 12)
    )
      throw Error('Проверьте эквалайзер в старом профиле. Данные не изменены.')
  }
  const queue = state.queue || []
  if (!Number.isSafeInteger(state.position) || state.position < 0 || state.position >= queue.length) {
    if (state.position)
      warning = queue.length
        ? 'Позиция в старой очереди недоступна.'
        : 'Старая очередь пуста. Сохранилась только позиция.'
    state.position = 0
    state.resume = null
  }
  const track = queue[state.position]
  if (
    !track ||
    (state.resume?.id !== track.id && state.resume?.id !== state.edits?.[track.id]?.id) ||
    !Number.isFinite(state.resume?.time) ||
    state.resume.time < 0
  ) {
    if (state.resume) warning = 'Время в старой очереди не совпало с треком. Начнём с начала.'
    state.resume = null
  }
  if (!state.journal && state.history) {
    state.journal = state.history
      .filter((t) => !t.failed)
      .map(({ title, artist, at }) => ({ title, artist, at }))
  }
  return { state, warning }
}

export function createWriter(commit, report) {
  let pending = {},
    flight = null,
    scheduled = false,
    paused = false
  function merge(earlier, later) {
    if (later.clearListening) delete earlier.listening
    const intervals = earlier.listening
    Object.assign(earlier, later)
    if (later.listening && intervals) earlier.listening = { ...intervals, ...later.listening }
    return earlier
  }
  async function drain() {
    while (!paused && Object.keys(pending).length) {
      const batch = pending
      pending = {}
      try {
        await commit(batch)
      } catch (e) {
        pending = merge(batch, pending)
        throw e
      }
    }
  }
  function flush() {
    if (!flight)
      flight = drain().finally(() => {
        flight = null
      })
    return flight.then(() => (!paused && Object.keys(pending).length ? flush() : undefined))
  }
  function put(changes) {
    merge(pending, changes)
    if (paused || scheduled || flight) return
    scheduled = true
    queueMicrotask(() => {
      scheduled = false
      flush().catch(report)
    })
  }
  return {
    put,
    flush,
    hold() {
      paused = true
    },
    resume() {
      paused = false
      return flush()
    },
  }
}

let initial = {}
export function storedValue(key, fallback) {
  return initial[key] ?? (typeof fallback === 'function' ? fallback() : fallback)
}
export const writer = createWriter(
  (patch) => window.music.call('storageWrite', patch),
  (error) => window.dispatchEvent(new CustomEvent('storage-full', { detail: error.message })),
)

export async function initialize(onStage = () => {}) {
  const { call } = window.music
  let warning = ''
  startup.begin()
  onStage('profile')
  let profile = await call('profileOpen')
  // Only a new on-device database asks for a Web Storage snapshot. Older profiles
  // with localStorage, SQL data or a pending transfer always keep their usual home.
  const firstLaunch = profile.needSnapshot === true && (
    window.localStorage.length === 0 ||
    (window.localStorage.length === 1 && window.localStorage.getItem('noctlume.fabric-start') != null)
  )
  if (profile.needSnapshot) {
    const legacy = legacyState(window.localStorage)
    warning = legacy.warning
    profile = await call('profileOpen', legacy.state)
  }
  startup.profileReady()
  onStage('library')
  await call('storageMount')
  initial = await call('storageRead')
  startup.opened()
  initial.profile = profile
  initial.firstLaunch =
    firstLaunch &&
    !profile.account &&
    !profile.unowned?.length &&
    !Object.keys(profile.groups || {}).length &&
    !initial.homeLayout
  return warning
}

export function releaseInitialState() {
  initial = {}
}
