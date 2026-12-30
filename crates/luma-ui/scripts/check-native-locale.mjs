// Static coverage of the application-owned Russian strings in the native UI.
// Dynamic titles, generated playlist names, search dictionaries and regexes are
// intentionally outside the label dictionary. Run from anywhere with Node 22+.
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../../../', import.meta.url))
const read = file => fs.readFileSync(path.join(root, file), 'utf8')
const hasRussian = /[а-яА-ЯёЁ]/u
const failures = []
const unresolved = new Map()
const counts = { files: 0, shared: 0, native: 0, bilingual: 0, formatted: 0, data: 0 }
const used = new Set()

function dictionary(file) {
  const text = read(file)
  const map = JSON.parse(text)
  const keys = [...text.matchAll(/^\s*("(?:\\.|[^"\\])*")\s*:/gm)].map(m => JSON.parse(m[1]))
  if (!keys.length || keys.length !== Object.keys(map).length) failures.push(file + ' contains duplicate keys or is not a flat dictionary')
  for (const [k,v] of Object.entries(map)) {
    if (!k || k.trim() !== k || typeof v !== 'string' || !v.trim() || untranslated(v))
      failures.push(file + ' · invalid entry ' + JSON.stringify(k))
  }
  return map
}
function untranslated(en) {
  // The actual playlist title must match the one on the service in every locale.
  return hasRussian.test(en.replaceAll('Luma · Мои файлы', ''))
}
const shared = dictionary('src/en.json')
const native = dictionary('crates/luma-ui/src/localization/native-en.json')
for (const k of Object.keys(native)) if (Object.hasOwn(shared,k)) failures.push('Use the shared dictionary for ' + k)

function* tokens(text) {
  // Rust normal/raw strings and character literals. Strip comments and ignore
  // quoted strings inside test-only modules, retaining source line numbers.
  const scan = /\/\/[^\n]*|\/\*[\s\S]*?\*\/|'(?:\\(?:u\{[^}]*\}|.)|[^\\'\n])'|(?:b?r)(#{0,16})"([\s\S]*?)"\1|"(?:\\[\s\S]|[^"\\])*"|#\[\s*cfg\s*\(\s*test\s*\)\s*\]|[{};]/gu
  let pendingTest = false
  let testDepth = 0
  let line = 1
  let end = 0
  for (const m of text.matchAll(scan)) {
    line += text.slice(end, m.index).split('\n').length - 1
    end = m.index
    const raw = m[0]
    if (pendingTest || testDepth) {
      if (raw === '{') { ++testDepth; pendingTest = false }
      if (raw === '}' && testDepth) --testDepth
      if (raw === ';' && !testDepth) pendingTest = false
      continue
    }
    if (raw.startsWith('#[')) { pendingTest = true; continue }
    if (raw[0] !== '"' && m[2] == null) continue
    const s = m[2] ?? raw.slice(1,-1).replace(/\\\r?\n\s*/g,'').replace(/\\(["\\])/g,'$1')
    if (hasRussian.test(s)) yield { raw, key: s.trim(), line, start:m.index, end:m.index+raw.length }
  }
}

function isData(file,s,raw) {
  if (s === 'Luma · Мои файлы' || (s.includes('Luma · Мои файлы') && !untranslated(s))) return true
  if (raw.startsWith('r') && /(?:\\|[?]|[|])/.test(s)) return true
  if (/^(?:\(\?i\)|\(\?:|\|?\(\?<!)/.test(s)) return true
  if (file === 'appearance.rs' && s === 'Русский') return true
  if (file === 'chrome.rs' && /^[a-zа-яё0-9 ]+$/.test(s) && /[a-z]/.test(s)) return true
  if (file === 'views/search/palette.rs' && /^[a-zа-яё ]+$/.test(s) && /[a-z]/.test(s)) return true
  if (file === 'views/search/rank.rs' && s.startsWith('йцукенг')) return true
  if (['catalog/local.rs','files/display.rs','files/health.rs'].includes(file) && /^(?:е|разные исполнители|разные артисты)$/.test(s)) return true
  if (file === 'files/catalog.rs' && /^(?:яндекс(?:[. ]музыка)?|файл|на устройстве)$/.test(s)) return true
  return file === 'sound/compare.rs' && s === 'Начало фрагмента за'
}
function serviceData(file,s) {
  // Parsers contain lower-case stems and synonyms. Export and artwork code in
  // luma-replay has its own English headings, covered by that crate's tests.
  if (file.startsWith('luma-discovery/') && (/^[а-яё]/u.test(s) || s.includes('\\p{L}'))) return true
  if (file.startsWith('luma-import/') && /^[а-яё]/u.test(s)) return true
  if (file==='luma-links/media.rs' && /^(?:локальный файл|неизвестный исполнитель)$/.test(s)) return true
  if (file === 'luma-import/parse/table.rs' && /^[a-zа-яё ]+$/.test(s)) return true
  if (file === 'luma-files/cache.rs' && s === 'список записей') return true
  if (file.startsWith('luma-replay/') && !/^(?:Отчёт больше|Недопустимая дата|Недоступ|Не удалось|Карточка больше)/.test(s)) return true
  return false
}
function formatted(file,s,before) {
  if (/^(?:Загрузка · \{\} из \{\}|Сочетание \{key\} занято|Яндекс Музыка · \{n\})$/.test(s)) return true
  if (file === 'luma-discovery/sense/mod.rs' && /^(?:Запусков в журнале|Пропусков|Теги|Совпадение) · \{\}$/.test(s)) return true
  if (file === 'luma-catalog/playback.rs' && ['{} · {rate} кбит/с','{} · {} кбит/с'].includes(s)) return true
  if (file === 'luma-files/tags.rs' && ['{bits} бит','{khz} кГц'].includes(s)) return true
  if (file === 'luma-runtime/media.rs' && s === 'FLAC · {quality} · {bits} бит · {khz} кГц') return true
  if (file === 'files/storage.rs' && /^(?:Ки|Ми|Ги|Ти)?Б$/.test(s)) return true
  if (!s.includes('{')) return false
  const pair = before.match(/\bif\s+english\(\)\s*\{\s*format!\(\s*"([^"]+)"[^;]*\}\s*else\s*\{\s*format!\(\s*$/s)
  return pair && !untranslated(pair[1]) && placeholders(s) === placeholders(pair[1])
}
function placeholders(s) {
  return [...s.matchAll(/\{([^}:]*)(?::[^}]*)?\}/g)].map(m => m[1] || '_').sort().join(',')
}
function countFile(file, source, service) {
  ++counts.files
  for (const token of tokens(source)) {
    const { raw,key:s,line,start,end } = token
    const before = source.slice(Math.max(start-550,0),start)
    const at = file + ':' + line
    // tr() uses the exact key. Trimming here used to hide runtime misses.
    if (/\btr\s*\(\s*$/.test(before) && /^"\s|\s"$/.test(raw))
      failures.push(at + ' · put surrounding spaces outside tr(): ' + raw)
    if ((s === 'е' && /\.replace\(\s*'ё',\s*$/.test(before)) || isData(file,s,raw) || (service && serviceData(file,s))) { ++counts.data; continue }
    if (!service && /\b(?:say|local|tr2)\s*\(\s*$/.test(before)) {
      const pair = source.slice(end,end+2000).match(/^\s*,\s*"((?:\\.|[^"\\])*)"\s*[,)]/)
      if (!pair || !pair[1].trim() || untranslated(pair[1]) || placeholders(pair[1])!==placeholders(s))
        failures.push(at + ' · missing or invalid English alternative for ' + s)
      ++counts.bilingual
      continue
    }
    if (formatted(file,s,before)) { ++counts.formatted; continue }
    if (!service && /(?:\.(?:heading|strong|label|button|on_hover_text|hint_text|small)|\b(?:RichText|Label|Button)::new)\(\s*$/.test(before))
      failures.push(at + ' · raw UI label bypasses translation · ' + s)
    if (Object.hasOwn(shared,s)) { ++counts.shared; used.add(s); continue }
    if (Object.hasOwn(native,s)) { ++counts.native; used.add(s); continue }
    if (!unresolved.has(s)) unresolved.set(s,at)
  }
}
function tree(dir, prefix = '') {
  for (const entry of fs.readdirSync(path.join(root,dir),{recursive:true}).sort()) {
    const file = entry.replaceAll('\\','/')
    if (!file.endsWith('.rs') || /(?:^|\/)(?:qa|tests?|localization)(?:[./]|_)/.test(file)) continue
    countFile(prefix+file,read(dir+'/'+file),Boolean(prefix))
  }
}
tree('crates/luma-ui/src')
for(const name of ['luma-catalog','luma-discovery','luma-engine','luma-files','luma-import','luma-links','luma-queue','luma-replay','luma-runtime'])
  tree('crates/'+name+'/src',name+'/')
tree('src-tauri/src/native','native/')

const report = { counts, sharedKeys:Object.keys(shared).length, nativeKeys:Object.keys(native).length, unresolved:Object.fromEntries(unresolved), failures, unused:Object.keys(native).filter(k=>!used.has(k)) }
if (process.argv.includes('--json')) console.log(JSON.stringify(report,null,2))
else {
  for(const failure of failures) console.error(failure)
  for(const [s,at] of unresolved) console.error(at + ' · missing English translation · ' + s)
  if (process.argv.includes('--unused')) for(const k of report.unused) console.log('Unused native key · ' + k)
  console.log((failures.length || unresolved.size ? 'FAIL' : 'PASS') + ' native RU/EN · ' +
      counts.files + ' Rust files · ' + counts.shared + ' shared labels · ' + counts.native + ' extra labels · ' +
      counts.bilingual + ' bilingual pairs · ' + counts.formatted + ' templates · ' + counts.data + ' non-label literals')
}
if (failures.length || unresolved.size) process.exitCode = 1
