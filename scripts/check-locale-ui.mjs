// From the repository root, set TEST_EXE and run node scripts/check-locale-ui.mjs.
// Both launches share only this disposable profile.
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { mkdirSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { launch } from './host-test.mjs'
import { silentWave } from './fixture.mjs'
const profile = 'locale-' + randomUUID()
const opts = { profile, exe: process.env.TEST_EXE, fixed: !!process.env.TEST_FIXED }
const root = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(root, { recursive: true })
const titles = ['Главная', 'Звук']
const files = titles.map((title, i) => ({
  id: 'local-locale-' + i,
  file: 'sample-' + i,
  title,
  artist: 'Настройки',
  album: 'Плейлисты',
  seconds: 2,
}))
const paths = {}
for (const { file } of files) {
  paths[file] = join(root, file + '.wav')
  writeFileSync(paths[file], silentWave(2))
}
writeFileSync(join(root, 'files.json'), JSON.stringify(paths))

// Keep expected labels independent of the runtime translator and of build-time dictionaries.
const labels = {
  ru: {
    home: 'Главная',
    customize: 'Настроить главную',
    files: 'Мои файлы',
    settings: 'Настройки',
    appearance: 'Интерфейс',
    language: 'Язык интерфейса',
    transparency: 'Снизить прозрачность',
    settingsSearch: 'Поиск настроек',
    sound: 'Звук',
    signal: 'Путь сигнала',
    player: 'В плеер',
    search: 'Поиск',
    input: 'Поиск музыки',
    all: 'Все',
    local: 'На устройстве',
    yandex: 'Яндекс',
    privacy: 'Поисковый запрос остаётся на этом компьютере.',
    tracks: 'Треки',
    artists: 'Артисты',
    play: 'Слушать',
    back: 'Назад',
    forward: 'Вперёд',
  },
  en: {
    home: 'Home',
    customize: 'Customize home',
    files: 'My files',
    settings: 'Settings',
    appearance: 'Interface',
    language: 'Interface language',
    transparency: 'Reduce transparency',
    settingsSearch: 'Search settings',
    sound: 'Sound',
    signal: 'Signal path',
    player: 'Back to player',
    search: 'Search',
    input: 'Search music',
    all: 'All',
    local: 'On this device',
    yandex: 'Yandex',
    privacy: 'Your search stays on this computer.',
    tracks: 'Tracks',
    artists: 'Artists',
    play: 'Play',
    back: 'Back',
    forward: 'Forward',
  },
}
const named = (scope, role, name) => scope.getByRole(role, { name, exact: true })
const button = (scope, name) => named(scope, 'button', name)
const nav = (p, name) => named(p.locator('aside'), 'radio', name)
const heading = (p, name) => p.getByRole('heading', { name, exact: true, level: 1 })
const picker = (p, lang) => named(p.locator('.preferences'), 'combobox', labels[lang].language)
const source = (p, name) => named(p.locator('main .searchOptions'), 'radio', name)
const track = (p, i) => p.locator('main [data-track="' + files[i].id + '"]')

async function home(p, lang) {
  const t = labels[lang]
  await p.locator('.homeView').waitFor()
  const later = p.getByRole('button', { name: /^(Решить позже|Decide later)$/ })
  if (await later.isVisible()) await later.click()
  await heading(p, t.home).waitFor()
  await button(p.locator('.homeHead'), t.customize).waitFor()
  assert.equal(await nav(p, t.home).getAttribute('aria-checked'), 'true')
  await nav(p, t.files).waitFor()
  await nav(p, t.search).waitFor()
  await button(p.locator('aside'), t.settings).waitFor()
}

async function checkTrack(p, lang, i) {
  const row = track(p, i)
  await row.waitFor()
  assert.equal(await row.locator('.names .title').innerText(), files[i].title, 'Track title was translated')
  assert.equal(
    await row.locator('.names button:not(.title)').innerText(),
    files[i].artist,
    'Artist was translated',
  )
  await button(row, labels[lang].play + ' ' + files[i].title).waitFor()
}

async function filesView(p, lang) {
  const t = labels[lang]
  await nav(p, t.files).click()
  await heading(p, t.files).waitFor()
  for (const i of [0, 1]) await checkTrack(p, lang, i)
  await button(p.locator('.arrows'), t.back).click()
  await home(p, lang)
  await button(p.locator('.arrows'), t.forward).click()
  await checkTrack(p, lang, 1)
  await nav(p, t.home).click()
  await home(p, lang)
}

async function switchLanguage(p, from, to) {
  const previous = labels[from],
    next = labels[to]
  const rail = p.locator('.prefsNav')
  await button(p.locator('aside'), previous.settings).click()
  await button(rail, previous.appearance).click()
  await heading(p, previous.appearance).waitFor()
  assert.equal(await picker(p, from).inputValue(), from)
  await p.evaluate(() => {
    window.localeDocument = document
  })
  await picker(p, from).selectOption(to)
  await heading(p, next.appearance).waitFor()
  assert(await p.evaluate(() => window.localeDocument === document), 'Changing language reloaded the page')
  assert.equal(await picker(p, to).inputValue(), to)
  await named(p, 'switch', next.transparency).waitFor()
  assert.equal(await rail.getByText(previous.appearance, { exact: true }).count(), 0)
  const search = named(rail, 'searchbox', next.settingsSearch)
  await search.fill(next.sound)
  await button(rail, next.sound).click()
  await heading(p, next.sound).waitFor()
  await named(p, 'heading', next.signal).waitFor()
  await search.clear()
  await button(rail, next.appearance).click()
  assert.equal(await picker(p, to).inputValue(), to)
  await button(rail, next.player).click()
  await home(p, to)
}

async function searchLocal(p, lang, restored = false) {
  const t = labels[lang]
  await nav(p, t.search).click()
  await heading(p, t.search).waitFor()
  const input = p.getByPlaceholder(t.input, { exact: true })
  assert.equal(await input.getAttribute('aria-label'), t.input)
  if (restored) assert.equal(await source(p, t.local).getAttribute('aria-checked'), 'true')
  // Change sources on the empty browse page. Queries only run against this device.
  for (const name of [t.all, t.yandex, t.local]) {
    await source(p, name).click()
    assert.equal(
      await source(p, name).getAttribute('aria-checked'),
      'true',
      'Source did not change to ' + name,
    )
  }
  await p.locator('main').getByText(t.privacy, { exact: true }).waitFor()
  await p.waitForFunction(
    async () => (await window.music.call('storageRead')).settings?.searchSource === 'На устройстве',
  )
  for (const i of [0, 1]) {
    await input.fill(titles[i])
    await input.press('Enter')
    await source(p, t.tracks).waitFor()
    await source(p, t.artists).waitFor()
    await checkTrack(p, lang, i)
    await track(p, 1 - i).waitFor({ state: 'detached' })
    assert.equal(await input.inputValue(), titles[i], 'The search query was translated')
    assert.equal(await source(p, t.local).getAttribute('aria-checked'), 'true')
    assert.equal(await source(p, t.tracks).getAttribute('aria-checked'), 'true')
  }
  await nav(p, t.home).click()
  await home(p, lang)
}

async function englishCards(p) {
  await button(p, 'Open Sense').click()
  const scenes = p.locator('.senseBody form .senseButtons button')
  await scenes.first().waitFor()
  const names = await scenes.allTextContents()
  assert.equal(names.length, 5)
  assert.doesNotMatch(names.join(' '), /[а-яё]/i)
  const body = p.locator('.senseBody')
  const query = body.getByLabel('Sense request', { exact: true })
  await query.fill('Focus for 7 hours')
  await button(body, 'Build mix').click()
  await body.getByText('Choose between 1 minute and 6 hours.', { exact: true }).waitFor()
  await query.fill('Road trip for 27 minutes, no repeats from the last week')
  await button(body, 'Build mix').click()
  await body.getByText('On the road / 27 min / No repeats · 7 days', { exact: true }).waitFor()
  // The journal contains the first track. The second keeps its original title and artist.
  await body.locator('.senseTracks strong').first().waitFor()
  assert.deepEqual(await body.locator('.senseTracks strong').allTextContents(), ['Звук · Настройки'])
  const notes = await body.locator('.senseTracks small').allTextContents()
  assert.doesNotMatch(notes.join(' '), /[а-яё]/i)
  await p.keyboard.press('Escape')
  await p.locator('.senseBody').waitFor({ state: 'hidden' })
  await button(p, 'Open Replay').click()
  const period = p.getByLabel('Replay period', { exact: true })
  await period.selectOption({ label: 'All' })
  assert.equal(await period.inputValue(), 'Всё')
  const canvas = p.locator('.replay canvas[role="img"]')
  await canvas.waitFor()
  await p.waitForFunction(() => document.querySelector('.replay canvas[role="img"]')?.getAttribute('aria-label')?.includes('All time'))
  const description = await canvas.getAttribute('aria-label')
  assert.match(description, /Track plays/)
  assert.doesNotMatch(description, /[а-яё]/i)
  await p.keyboard.press('Escape')
  await canvas.waitFor({ state: 'hidden' })
  console.log('PASS English Sense input, errors and matching, Replay with original period keys and no metadata in the poster')
}

async function confirmMetadata(p) {
  const stored = await p.evaluate(async () =>
    (await window.music.call('storageRead')).files.map(({ id, title, artist, album }) => ({
      id,
      title,
      artist,
      album,
    })),
  )
  assert.deepEqual(
    stored,
    files.map(({ id, title, artist, album }) => ({ id, title, artist, album })),
  )
}

await launch(async (p) => {
  p.setDefaultTimeout(15000)
  await p.evaluate(async (files) => {
    await window.music.call('storageWrite', {
      files,
      journal: [{ ...files[0], at: Date.now() }],
      settings: { originals: false, updates: false, sounds: false, autoplay: false, tray: false },
    })
  }, files)
  await p.reload()
  await p.locator('.homeHead h1').waitFor()
  if ((await p.locator('.homeHead h1').innerText()) === 'Home') {
    await home(p, 'en')
    await switchLanguage(p, 'en', 'ru')
  }
  await home(p, 'ru')
  await switchLanguage(p, 'ru', 'en')
  await englishCards(p)
  await filesView(p, 'en')
  await searchLocal(p, 'en')
  await confirmMetadata(p)
  console.log('PASS RU → EN in place, settings, navigation, on-device search and untouched user metadata')
}, opts)

await launch(async (p) => {
  p.setDefaultTimeout(15000)
  await home(p, 'en')
  await searchLocal(p, 'en', true)
  await switchLanguage(p, 'en', 'ru')
  await filesView(p, 'ru')
  await searchLocal(p, 'ru', true)
  await confirmMetadata(p)
  console.log(
    'PASS EN persisted across process restart, EN → RU in place, stable source and original track names',
  )
}, opts)
