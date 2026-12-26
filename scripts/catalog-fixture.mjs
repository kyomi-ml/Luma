// Minimal ID3v2.3 text frames followed by silence, with no external media or profile access.
const tags = {
  TIT2: 'Sample', TPE1: 'Guest', TPE2: 'Host', TALB: 'Test',
  TRCK: '07/12', TPOS: '2/3', TYER: '2021', TCMP: '1',
}
const frames = Buffer.concat(Object.entries(tags).map(([id, value]) => {
  const data = Buffer.from('\0' + value)
  const header = Buffer.alloc(10)
  header.write(id)
  header.writeUInt32BE(data.length, 4)
  return Buffer.concat([header, data])
}))
const id3 = Buffer.from([73, 68, 51, 3, 0, 0, 0, 0, frames.length >> 7, frames.length & 127])
const silent = Buffer.alloc(417)
silent.set([255, 251, 144, 0])
export const taggedSample = Buffer.concat([id3, frames, silent, silent, silent])
