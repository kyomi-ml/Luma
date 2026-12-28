import { importLayout, layoutOf } from './homeLayout.mjs'

export const palettes = ['black', 'graphite', 'silver']
export const densities = ['compact', 'regular', 'relaxed']
export const scales = [100, 115, 130, 150]
const limit = (value, fallback) => (Number.isInteger(value) && value >= 0 && value <= 100 ? value : fallback)
export const frostRadius = (frost) => 12 + limit(frost, 50) * 0.4

// Keep visual settings explicitly allowlisted. Paths, blobs, profile names,
// playback preferences and account information never enter a theme file.
export function appearance(value) {
  return {
    silver: palettes.includes(value?.silver) ? value.silver : 'graphite',
    glass: limit(value?.glass, 100),
    shimmer: limit(value?.shimmer, 50),
    grain: limit(value?.grain, 0),
    frost: limit(value?.frost, 50),
    density: densities.includes(value?.density) ? value.density : 'regular',
    uiScale: scales.includes(value?.uiScale) ? value.uiScale : 100,
  }
}

export const themeOf = (settings, layout) => ({
  type: 'noctlume.theme',
  version: 1,
  look: appearance(settings),
  home: layoutOf(layout),
})

export function importTheme(value) {
  if (
    !value ||
    value.type !== 'noctlume.theme' ||
    value.version !== 1 ||
    Object.keys(value).length !== 4 ||
    !value.look ||
    !value.home ||
    Object.keys(value.home).length !== 3
  )
    throw Error('theme')
  const clean = appearance(value.look)
  const keys = Object.keys(clean)
  if (Object.keys(value.look).length !== keys.length || keys.some((k) => value.look[k] !== clean[k]))
    throw Error('theme')
  const home = importLayout({ type: 'noctlume.home', version: 1, ...value.home })
  return themeOf(clean, home)
}

export function themeList(rows) {
  const valid = []
  for (const row of Array.isArray(rows) ? rows.slice(0, 12) : []) {
    if (
      typeof row?.name !== 'string' ||
      row.name.length > 40 ||
      !row.name.trim() ||
      valid.some((item) => item.name === row.name)
    )
      continue
    try {
      valid.push({ name: row.name, theme: importTheme(row.theme) })
    } catch {}
  }
  return valid
}

export function homePreset(layout, mode) {
  if (mode === 'current') return layoutOf(layout)
  const lead =
    mode === 'library' ? ['resume', 'files', 'lists', 'recent'] : ['wave', 'chart', 'albums', 'recent']
  return layoutOf({
    order: [...lead, ...layout.order],
    hidden: layout.hidden.filter((key) => !lead.includes(key)),
    start: layout.start,
  })
}

// Both the preferences pane and the live preview use identical optical values.
// The old 100% defaults are preserved. Apply density independently of type size.
export function appearanceAttributes(look, material = null) {
  const { silver, glass, density, uiScale, shimmer, grain, frost } = appearance(look)
  const light = silver === 'black' ? 0.15 : silver === 'silver' ? 0.46 : 0.33
  const ratio = uiScale / 100
  const spacing = density === 'compact' ? 0.8 : density === 'relaxed' ? 1.24 : 1
  const tone = material ? materialTone(material.pixels, frost) : null
  return {
    'data-palette': silver,
    'data-size': uiScale === 100 ? undefined : uiScale,
    'data-spacing': density === 'regular' ? undefined : density,
    'data-custom-glass': shimmer === 50 && !grain && frost === 50 ? undefined : '',
    'data-material-ink': tone?.ink,
    style: {
      '--silver-light': (light * glass) / 50,
      '--pane-strength': glass + '%',
      '--silver-shine': (0.018 + 0.00105 * glass) * (0.35 + shimmer * 0.013),
      '--silver-grain': grain * 0.0015,
      '--silver-haze': frostRadius(frost) + 'px',
      '--silver-rim': 0.04 + shimmer * 0.002,
      '--material-luminance': tone ? tone.shade : undefined,
      '--material-ink': tone?.ink,
      '--ui-scale': ratio,
      '--ui-spacing': spacing,
      '--ui-track-height': Math.round(Math.max(46, 56 * spacing + 40 * (ratio - 1))) + 'px',
    },
  }
}

// Relative luminance of the actual decoded thumbnail, converted to a
// contrast-safe pair for captions that sit directly over the material.
export function materialTone(pixels, matte = 50) {
  let total = 0,
    count = 0
  const channel = (v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)
  for (let i = 0; i + 3 < pixels.length; i += 4) {
    const alpha = pixels[i + 3] / 255
    total += (alpha * (0.2126 * pixels[i] + 0.7152 * pixels[i + 1] + 0.0722 * pixels[i + 2])) / 255
    count++
  }
  const brightness = count ? total / count : 0
  const shade = Math.round(255 * brightness * (1 - 0.004 * limit(matte, 50)))
  const luminance = channel(shade / 255)
  const black = (luminance + 0.05) / 0.05
  const white = 1.05 / (luminance + 0.05)
  return { brightness, shade, ink: black >= white ? 'black' : 'white', ratio: Math.max(black, white) }
}

export function releaseDue(previous, version, firstLaunch) {
  return !firstLaunch && typeof version === 'string' && version !== previous
}
