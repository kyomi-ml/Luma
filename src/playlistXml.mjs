// Restricted playlist XML reader for workers. No DOM, URI resolution, DTD loader,
// stylesheet processing or expansion of user-defined entities.
const appleDTD = /^<!DOCTYPE\s+plist\s+PUBLIC\s+"-\/\/Apple(?: Computer)?\/\/DTD PLIST 1\.0\/\/EN"\s+"https?:\/\/www\.apple\.com\/DTDs\/PropertyList-1\.0\.dtd"\s*>$/
const entities = { amp: '&', lt: '<', gt: '>', apos: "'", quot: '"' }

function unescapeXml(text, fail) {
  if (!text.includes('&')) return text
  // Avoid materializing millions of regex matches for a hostile entity flood.
  if (text.length > 65_536) fail('IMPORT_INVALID')
  return text.replace(/&(?:(amp|lt|gt|apos|quot|#\d{1,7}|#x[\da-fA-F]{1,6});)?/g, (_, key) => {
    if (!key) fail('IMPORT_UNSAFE_XML')
    if (key in entities) return entities[key]
    const n = key[1] === 'x' ? Number.parseInt(key.slice(2), 16) : Number(key.slice(1))
    if (n > 0x10ffff || (n >= 0xd800 && n <= 0xdfff) || (n < 32 && ![9, 10, 13].includes(n))) fail('IMPORT_INVALID')
    return String.fromCodePoint(n)
  })
}

function plistValue(node, parent, fail) {
  if (node.name === 'plist') {
    if (parent || !(node.value instanceof Map)) fail('IMPORT_UNSUPPORTED')
    return node.value
  }
  if (!parent) fail('IMPORT_UNSUPPORTED')
  if (node.name === 'key') {
    if (parent.name !== 'dict' || parent.key !== undefined || node.text.length > 256) fail('IMPORT_INVALID')
    parent.key = node.text
    return
  }
  let value
  switch (node.name) {
    case 'array':
    case 'dict':
      if (node.key !== undefined || node.text.trim()) fail('IMPORT_INVALID')
      value = node.value
      break
    case 'string':
    case 'integer': value = node.text; break
    case 'true': value = true; break
    case 'false': value = false; break
    case 'date':
    case 'real':
    case 'data': value = null; break
    default: fail('IMPORT_UNSUPPORTED')
  }
  if (parent.name === 'dict' && parent.key !== undefined) {
    parent.value.set(parent.key, value)
    parent.key = undefined
  } else if (parent.name === 'array') parent.value.push(value)
  else if (parent.name === 'plist' && parent.value === undefined) parent.value = value
  else fail('IMPORT_INVALID')
}

function appleLists(library, maxRows, fail) {
  const tracks = library.get('Tracks')
  if (!(tracks instanceof Map)) fail('IMPORT_UNSUPPORTED')
  if (tracks.size > maxRows) fail('IMPORT_TOO_MANY_ROWS')
  const byId = new Map()
  for (const [id, info] of tracks) {
    if (!(info instanceof Map)) continue
    byId.set(id, {
      title: info.get('Name'),
      artist: info.get('Artist') || info.get('Album Artist'),
      album: info.get('Album'),
      durationMs: info.get('Total Time'),
    })
  }
  const playlists = library.get('Playlists')
  const lists = []
  if (Array.isArray(playlists)) {
    for (const playlist of playlists) {
      if (!(playlist instanceof Map) || playlist.get('Folder')) continue
      const refs = playlist.get('Playlist Items')
      if (!Array.isArray(refs)) continue
      if (lists.length >= maxRows || refs.length > maxRows) fail('IMPORT_TOO_MANY_ROWS')
      lists.push({
        name: playlist.get('Name'),
        items: refs.map(ref => ref instanceof Map ? byId.get(ref.get('Track ID')) : null),
      })
    }
  }
  return lists.length ? lists : [{ items: [...byId.values()] }]
}

export function xmlPlaylists(text, maxRows, fail) {
  const stack = []
  const wpl = { items: [] }
  const tag = /<(\/?)([a-zA-Z_:][\w.:-]{0,79})\s*/y
  const attr = /([a-zA-Z_:][\w.:-]{0,79})\s*=\s*(?:"([^"<]*)"|'([^'<]*)')\s*/y
  let i = 0, count = 0, root, library
  while (i < text.length) {
    const current = stack.at(-1)
    if (text[i] !== '<') {
      const next = text.indexOf('<', i)
      const end = next < 0 ? text.length : next
      const chunk = unescapeXml(text.slice(i, end), fail)
      if (current) current.text += chunk
      else if (chunk.trim()) fail('IMPORT_INVALID')
      i = end
      continue
    }
    if (text.startsWith('<!--', i)) {
      const end = text.indexOf('-->', i + 4)
      if (end < 0) fail('IMPORT_INVALID')
      i = end + 3
      continue
    }
    if (text.startsWith('<![CDATA[', i)) {
      const end = text.indexOf(']]>', i + 9)
      if (!current || end < 0) fail('IMPORT_INVALID')
      current.text += text.slice(i + 9, end)
      i = end + 3
      continue
    }
    if (text.startsWith('<!', i) || text.startsWith('<?', i)) {
      const end = text.indexOf('>', i + 2)
      if (root || end < 0 || end - i > 1024) fail('IMPORT_UNSAFE_XML')
      const declaration = text.slice(i, end + 1)
      if (!appleDTD.test(declaration) && !/^<\?(?:xml|wpl)\s+[^<>]*\?>$/i.test(declaration)) fail('IMPORT_UNSAFE_XML')
      i = end + 1
      continue
    }
    tag.lastIndex = i
    const match = tag.exec(text)
    if (!match) fail('IMPORT_INVALID')
    const name = match[2]
    i = tag.lastIndex
    if (!match[1]) {
      if (root && !current) fail('IMPORT_INVALID')
      root ||= name
      if (root !== 'plist' && root !== 'smil') fail('IMPORT_UNSUPPORTED')
      if (++count > maxRows * 12 || stack.length >= 40) fail('IMPORT_INVALID')
      const node = { name, text: '' }
      if (root === 'smil' && name === 'media') node.attributes = Object.create(null)
      if (name === 'dict') node.value = new Map()
      if (name === 'array') node.value = []
      let attributes = 0
      while (text[i] !== '>' && text[i] !== '/') {
        attr.lastIndex = i
        const part = attr.exec(text)
        if (!part || ++attributes > 32) fail('IMPORT_INVALID')
        const value = unescapeXml(part[2] ?? part[3], fail)
        if (node.attributes) node.attributes[part[1].toLowerCase()] = value
        i = attr.lastIndex
      }
      stack.push(node)
      if (text[i++] === '>') continue
    }
    const node = stack.pop()
    if (node?.name !== name || text[i++] !== '>') fail('IMPORT_INVALID')
    if (root === 'plist') {
      const parent = stack.at(-1)
      if ((parent?.value instanceof Map && parent.value.size >= maxRows) ||
        (Array.isArray(parent?.value) && parent.value.length >= maxRows)) fail('IMPORT_TOO_MANY_ROWS')
      library = plistValue(node, parent, fail)
    }
    else if (node.name === 'title' && stack.at(-1)?.name === 'head') wpl.name = node.text
    else if (node.attributes) {
      if (wpl.items.length >= maxRows) fail('IMPORT_TOO_MANY_ROWS')
      const { title, artist, author, album, src } = node.attributes
      wpl.items.push({ title, artist: artist || author, album, url: src })
    }
  }
  if (stack.length || !root) fail('IMPORT_INVALID')
  return root === 'smil' ? [wpl] : appleLists(library, maxRows, fail)
}
