// An internal transport snapshot. Adapters project only the fields they need.
// In particular mediaKey and the original track must never cross a public boundary.
export function mediaText(value) {
  if (typeof value !== 'string' || value.length > 512) return ''
  const text = value
    .normalize('NFKC')
    .replace(/[\p{C}\s]+/gu, ' ')
    .trim()
  if (!text || /^(?:Локальный файл|Неизвестный исполнитель)$/i.test(text)) return ''
  if (
    /[\\/@=%?#]|(?:^|\s)[a-z]:|https?:|file:|www\.|\b(?:token|secret|bearer|password|cookie)\b/i.test(
      text.replace(/\bac\/dc\b/gi, 'ACDC'),
    ) ||
    /\.(?:mp3|wav|flac|ogg|opus|aac|m4[ab]|aiff?|ape|wma|webm|mp4)(?:\s|$)/i.test(text)
  )
    return ''
  return [...text].slice(0, 180).join('')
}

// A single timed line can contain punctuation that is not valid in track
// metadata. Reject paths, addresses and credential-looking text before IPC.
export function mediaLine(value) {
  if (typeof value !== 'string' || value.length > 1024) return ''
  const text = value.normalize('NFKC').replace(/[\p{C}\s]+/gu, ' ').trim()
  if (
    /[\\/@=]|(?:^|\s)[a-z]:|https?:|file:|www\.|\b(?:token|secret|bearer|password|cookie)\b/i.test(text) ||
    /\.(?:mp3|wav|flac|ogg|opus|aac|m4[ab]|aiff?|ape|wma|webm|mp4)(?:\s|$)/i.test(text)
  ) return ''
  return [...text].slice(0, 240).join('')
}

export function mediaCover(url) {
  if (typeof url !== 'string' || url.length > 384) return ''
  // Old catalogue entries can use a mirror or an unexpanded size template.
  // Rebuild only the public artwork path, never a local URL or query string.
  const parts = /^https:\/\/(?:avatars\.yandex\.(?:net|ru)|avatars\.mds\.yandex\.net|music-avatars\.music\.yandex\.net)\/get-music-content\/(\d+)\/([a-z0-9._-]+)\/(\d{2,4}x\d{2,4}|orig|%%)$/i.exec(url)
  if (!parts || parts[2] === '..' || parts[2] === '.') return ''
  const [, bucket, key, size] = parts
  return 'https://avatars.yandex.net/get-music-content/' + bucket + '/' + key + '/' + (size === '%%' ? '400x400' : size)
}

// Discord itself is opt-in. Preserve any explicit choice about artwork.
export function discordCoverEnabled(settings) {
  return settings.discordCover === undefined || settings.discordCover === true
}

// Old local imports can lack provenance. Do not assume a title was embedded.
export function filenameTitle(track) {
  return (
    !!track?.titleFromFile ||
    (!!(track?.file || String(track?.id).startsWith('local-')) && track?.titleFromFile !== false)
  )
}

const seconds = (value) => (Number.isFinite(value) && value > 0 ? value : 0)

export function mediaState(p, settings = {}) {
  const t = p.active
  const hidden = !!(settings.privateMode || p.privateTrack)
  const loading = !!p.loading || p.transportStatus?.kind === 'stalled'
  const duration = t ? seconds(p.duration) || seconds(t.seconds) : 0
  const time = t ? seconds(p.elapsed) : 0
  const title = !hidden && !filenameTitle(t) ? mediaText(t?.title) : ''
  const next = p.manualNextSlot ?? p.nextSlot
  return {
    mediaKey: t?.id ?? null,
    status: loading ? 'loading' : !t ? 'stopped' : p.playing ? 'playing' : 'paused',
    private: hidden,
    title: hidden ? 'Luma' : title,
    artist: title ? mediaText(t.artist) : '',
    album: title ? mediaText(t.album) : '',
    cover: title ? mediaCover(t.cover) : '',
    position: duration ? Math.min(time, duration) : time,
    duration,
    rate: Number.isFinite(p.rate) && p.rate > 0 ? p.rate : 1,
    canPlay: !!(t || p.selected) && !p.playing && !p.loading,
    canPause: !!(p.playing || p.loading),
    canNext:
      Number.isInteger(next) && t
        ? next >= 0 || (!p.finite && !!p.suggestion)
        : !!(p.selected || t || p.queue?.length),
    canPrevious: !!t,
    canSeek: !!t && !loading && duration > 0 && (p.canSeek ?? seconds(p.duration) > 0),
  }
}

export function mediaAction(p, action, position) {
  const state = mediaState(p)
  if (
    (action === 'play' && state.canPlay) ||
    (action === 'pause' && state.canPause) ||
    (action === 'toggle' && (state.canPlay || state.canPause))
  )
    p.toggle()
  else if (action === 'next' && state.canNext) p.step(1)
  else if (action === 'previous' && state.canPrevious) p.step(-1)
  else if (action === 'seek' && state.canSeek && Number.isFinite(position))
    return p.seek(Math.max(0, Math.min(position, state.duration))) !== false
  else return false
  return true
}
