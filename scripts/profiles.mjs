import { writeFileSync } from 'node:fs'
const root = 'https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/'
const rows = (await (await fetch(root + 'results/INDEX.md')).text()).split('\n')
const profiles = {}
for (const name of [
  'Apple AirPods Pro 2 (ANC mode)',
  'Sony WH-1000XM4',
  'Sony WH-1000XM5',
  'Audio-Technica ATH-M50x',
  'Beyerdynamic DT 770 Pro (80 Ohm)',
  'HyperX Cloud II',
  'Sennheiser HD 600',
  'Sennheiser HD 650',
  'Samsung Galaxy Buds2 Pro',
  'Moondrop Aria',
  'Apple AirPods Max',
  'Sony WF-1000XM4',
  'Logitech G Pro X',
  'SteelSeries Arctis 7',
]) {
  const row = rows.find((l) => l.startsWith('- [' + name + ']('))
  if (!row) continue
  const path = row.split('](./')[1].split(') by ')[0]
  const r = await fetch(root + 'results/' + path + '/' + encodeURIComponent(name) + '%20ParametricEQ.txt')
  if (!r.ok) continue
  const s = await r.text()
  const filters = Array.from(
    s.matchAll(/ON (PK|LSC?|HSC?) Fc +([\d.]+) Hz Gain +([-\d.]+) dB Q +([\d.]+)/g),
    (m) => [m[1], +m[2], +m[3], +m[4]],
  )
  if (filters.length)
    profiles[name] = { source: row.split(') by ')[1], preamp: +s.match(/Preamp: ([-\d.]+)/)[1], filters }
}
console.log(Object.keys(profiles))
if (Object.keys(profiles).length > 3) writeFileSync('src/profiles.json', JSON.stringify(profiles))
for (const [url, file] of [
  [root + 'LICENSE', 'models/AutoEq-LICENSE.txt'],
  ['https://raw.githubusercontent.com/facebookresearch/demucs/main/LICENSE', 'models/Demucs-LICENSE.txt'],
  [
    'https://raw.githubusercontent.com/microsoft/onnxruntime/main/ThirdPartyNotices.txt',
    'models/ORT-NOTICES.txt',
  ],
]) {
  const r = await fetch(url)
  console.log(file, r.status)
  if (r.ok) writeFileSync(file, await r.text())
}
