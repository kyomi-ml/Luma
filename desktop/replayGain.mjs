// music-metadata reports gain in dB and peak as a linear ratio.
export function readGain(common) {
  const values = {}
  for (const [mode, prefix] of [
    ['track', 'replayGainTrack'],
    ['album', 'replayGainAlbum'],
  ]) {
    const db = common?.[prefix + 'Gain']?.dB
    const peak = common?.[prefix + 'Peak']?.ratio
    if (Number.isFinite(db) && Math.abs(db) <= 60) {
      values[mode] = { db }
      if (Number.isFinite(peak) && peak > 0) values[mode].peak = peak
    }
  }
  return values.track || values.album ? values : null
}
