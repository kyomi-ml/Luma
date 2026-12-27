import { launch, waitForHost } from './host-test.mjs'
import { chooseFolder } from './choose-folder070.mjs'
import { join } from 'node:path'
import { readFileSync } from 'node:fs'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'

const profile = 'home-audio-' + randomUUID()
const opts = { profile, exe:process.env.TEST_EXE }
const tools = p => ({
  button: name => p.getByRole('button',{name,exact:true}),
  settings: async name => {
    if (!(await p.locator('.prefsNav').isVisible())) await p.getByText('Настройки',{exact:true}).first().click()
    await p.locator('.prefsNav nav').getByRole('button',{name, exact:true}).click()
  },
})
await launch(async (p, ctx, root, pid) => {
  const { button, settings } = tools(p)
  await p.locator('.homeStart').waitFor()
  await p.locator('.homeStart .skipStart').click()
  await button('Настроить главную').click()
  const file = join(root, 'layout.json')
  await Promise.all([chooseFolder(pid,file,true),button('Экспорт раскладки').click()])
  await p.getByText('Раскладка сохранена в файл.').waitFor()
  const layout = JSON.parse(readFileSync(file,'utf8'))
  assert.deepEqual(Object.keys(layout).sort(), ['hidden','order','start','type','version'])
  assert(layout.order.includes('sense') && layout.order.includes('replay'))
  await Promise.all([chooseFolder(pid,file,true),button('Импорт раскладки').click()])
  await p.getByText(/Открыт предпросмотр/).waitFor()
  await button('Готово').click()
  await settings('Звук')
  await p.locator('.signalPath').waitFor()
  await settings('Эквалайзер')
  await p.locator('.parametricEQ summary').click()
  await button('Добавить полосу').click()
  const band = p.locator('.parametricEQ fieldset')
  await band.waitFor()
  const hz = band.locator('input').first()
  await hz.focus()
  await p.keyboard.press('ArrowRight')
  assert.equal(await hz.inputValue(),'1001')
  await waitForHost(p, async()=> (await window.music.call('storageRead')).eq?.peq?.[0]?.hz===1001)
  console.log('PASS guest start, native layout export and import, signal path and PEQ write')
},opts)
await launch(async p=>{
  const {button,settings} = tools(p)
  await p.locator('.homeView').waitFor()
  assert.equal(await p.locator('.homeStart').count(),0)
  await settings('Эквалайзер')
  await p.locator('.parametricEQ summary').click()
  assert.equal(await p.locator('.parametricEQ input').first().inputValue(),'1001')
  await button('Убрать полосу 1').click()
  assert.equal(await p.locator('.parametricEQ fieldset').count(),0)
  console.log('PASS home dismissal and PEQ across restart')
},opts)
