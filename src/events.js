import { useEffect, useRef, useState } from 'react'
import { call, saved } from './player'
import { defaultKeys } from './preferences.mjs'
import { tr } from './uiText.mjs'
export const releaseRepo = 'kyomi-ml/noctlume'
// A blank repository used to mean local-only checks. Keep that opt-out on upgrade.
export const automaticUpdates = (settings) =>
  settings.updates === true && String(settings.repo).toLowerCase() === releaseRepo
let soundOptions = {},
  last = 0
// Bound decoder and media pipeline lifetime even when dozens of controls are used.
const sounds = []
let soundIndex = 0
export function sound(id) {
  if (soundOptions.sounds === false || performance.now() - last < 75) return
  last = performance.now()
  const slot = soundIndex++ % 2
  const a = (sounds[slot] ??= new Audio())
  const src = '/sounds/' + id + '.mp3'
  if (a.getAttribute('src') !== src) a.src = src
  a.volume = soundOptions.soundVolume ?? 0.23
  a.currentTime = 0
  a.play().catch(() => {})
}
const mapping = {
  Назад: 'back',
  Вперёд: 'forward',
  'Скопировать код': 'copy',
  Войти: 'login',
  Свернуть: 'minimize',
  Развернуть: 'maximize',
  'Во весь экран': 'fullscreen_enter',
  'Выйти из полноэкранного режима': 'fullscreen_exit',
  'Мини-плеер': 'window_pin',
  'Развернуть плеер': 'window_unpin',
  Ещё: 'menu_open',
  Закрыть: 'dialog_close',
  'Добавить файлы': 'import_file',
  Экспорт: 'export_file',
  Импорт: 'import_file',
  Визуализатор: 'fullscreen_enter',
  'Выйти из просмотра': 'fullscreen_exit',
}
export function useExperience(settings, p, notice) {
  soundOptions = settings
  const current = useRef()
  current.current = { settings, p, notice }
  const [hidden, setHidden] = useState(document.hidden)
  const [overlay, setOverlay] = useState(false)
  const [follow, setFollow] = saved('following', {})
  const [alerts, setAlerts] = saved('news', [])
  useEffect(() => {
    const onClick = (e) => {
      const b = e.target.closest('button,input,select,[role=radio],.track')
      if (!b || b.disabled) return
      const name = b.title || b.getAttribute('aria-label') || b.textContent.trim()
      const effect =
        b.type === 'checkbox'
          ? b.checked
            ? 'toggle_on'
            : 'toggle_off'
          : b.type === 'range'
            ? null
            : b.closest('nav,[role=radiogroup]')
              ? 'tab_change'
              : name === 'Лайк'
                ? b.classList.contains('active')
                  ? 'favorite_remove'
                  : 'favorite_add'
                : mapping[name] || 'glass_soft'
      if (effect) sound(effect)
    }
    const show = () => setHidden(document.hidden)
    const keys = (e) => {
      if (e.key === 'Escape') sound('dialog_close')
    }
    const handle = window.music.events((event, data) => {
      if (event === 'overlayClosed') setOverlay(false)
      if (event === 'sound') sound(data)
      if (event === 'remoteExpired') notice('Срок работы пульта истёк')
    })
    document.addEventListener('visibilitychange', show)
    document.addEventListener('click', onClick, true)
    document.addEventListener('keydown', keys)
    sound('app_open')
    let busy = false,
      prior
    async function detect() {
      if (busy) return
      busy = true
      try {
        const device = await call('device').catch(() => ({ id: '', name: 'Нет устройства' }))
        if (device.id !== prior) {
          const { settings, p } = current.current
          if (prior && settings.pauseDisconnect && p.playing) {
            p.toggle()
            notice('Смена устройства · пауза')
          }
          prior = device.id
          p.setDevice(device)
        }
      } finally {
        busy = false
      }
    }
    detect()
    const timer = setInterval(() => {
      const { p, settings } = current.current
      if (p.playing || settings.pauseDisconnect || Object.keys(settings.outputs || {}).length) detect()
    }, 2200)
    navigator.mediaDevices?.addEventListener('devicechange', detect)
    return () => {
      handle()
      clearInterval(timer)
      navigator.mediaDevices?.removeEventListener('devicechange', detect)
      document.removeEventListener('visibilitychange', show)
      document.removeEventListener('click', onClick, true)
      document.removeEventListener('keydown', keys)
    }
  }, [])
  useEffect(() => {
    if (!settings.keysOn) return
    call('hotkeys', settings.keys || defaultKeys).catch((e) => notice(e.message))
    return () => {
      call('hotkeys', {}).catch(() => {})
    }
  }, [settings.keysOn, settings.keys])
  useEffect(() => {
    if (!automaticUpdates(settings)) return
    let active = true
    const check = () =>
      call('checkVersion')
        .then((v) => {
          if (active && v.update) {
            sound('update_ready')
            notice(tr('Доступна версия ') + v.latest + tr(' · Настройки → Хранилище'))
          }
        })
        .catch(() => {})
    const timer = setInterval(check, 86400000),
      start = setTimeout(check, 4000)
    return () => {
      active = false
      clearInterval(timer)
      clearTimeout(start)
    }
  }, [settings.updates, settings.repo])
  useEffect(() => {
    if (!overlay) return
    const t = p.active
    let expired = false,
      rows = [],
      prev
    function update() {
      const { p } = current.current
      const next = rows.findLast((r) => r.time <= p.elapsed)?.text || p.active?.title || 'noctlume'
      if (next !== prev) {
        prev = next
        call('caption', next).catch(() => {})
      }
    }
    async function load() {
      const txt = t?.file ? t.lyrics : t ? await call('lyrics', t.id, !!t.audio).catch(() => '') : ''
      if (expired) return
      rows = (txt || '')
        .split(/\r?\n/)
        .map((x) => x.match(/^\[(\d+):([\d.]+)\](.*)/))
        .filter(Boolean)
        .map((m) => ({ time: +m[1] * 60 + Number(m[2]), text: m[3] }))
      prev = null
      if (!rows.length && t) notice('Для этой записи нет синхронизированного текста')
    }
    load()
    const start = setTimeout(() => {
        prev = null
        update()
      }, 950),
      timer = setInterval(update, 300)
    return () => {
      expired = true
      clearTimeout(start)
      clearInterval(timer)
    }
  }, [overlay, p.active?.id, p.active?.file])
  const followRef = useRef(follow)
  followRef.current = follow
  const checking = useRef(false)
  async function checkArtists(silent = false) {
    if (checking.current) return
    checking.current = true
    let total = 0,
      failed = 0
    try {
      for (const [id, artist] of Object.entries(followRef.current)) {
        try {
          const info = await call('artist', id, false)
          if (!info.albums?.length || !followRef.current[id]) continue
          const next = info.albums.filter((a) => !artist.known.includes(a.id))
          if (next.length && artist.known.length) {
            total += next.length
            setAlerts((old) => [...next.map((a) => ({ ...a, artist: artist.title })), ...old].slice(0, 40))
          }
          setFollow((old) =>
            old[id]
              ? {
                  ...old,
                  [id]: {
                    ...artist,
                    known: [...new Set([...artist.known, ...info.albums.map((a) => a.id)])].slice(-800),
                  },
                }
              : old,
          )
        } catch {
          failed++
        }
      }
      if (total) {
        notice('Новых релизов · ' + total)
        sound('success')
      } else if (!silent) notice(failed ? 'Не все артисты доступны' : 'Новых релизов нет')
    } finally {
      checking.current = false
    }
  }
  useEffect(() => {
    const initial = setTimeout(() => checkArtists(true), 14000),
      timer = setInterval(() => checkArtists(true), 21600000)
    return () => {
      clearTimeout(initial)
      clearInterval(timer)
    }
  }, [])
  return {
    hidden,
    overlay,
    async toggleOverlay() {
      try {
        await call('overlay', !overlay)
        setOverlay(!overlay)
      } catch (e) {
        notice(e.message)
      }
    },
    follow,
    setFollow,
    alerts,
    setAlerts,
    checkArtists,
  }
}
