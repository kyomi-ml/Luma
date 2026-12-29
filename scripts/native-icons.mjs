// Rebuild the native atlas only after upgrading Lucide or adding an icon.
// Rendering pinned React components keeps optics and the upstream license
// consistent across both renderers. No Chromium dependency at runtime.
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import * as icons from 'lucide-react'
import { chromium } from 'playwright-core'
import { readFile, readdir, writeFile, copyFile, mkdir } from 'node:fs/promises'

const requested = new Set(('ArrowRight ArrowDownUp BookOpen ChevronUp Folder CirclePlus Clock4 Compass Disc3 FileMusic Heart Headphones History List ListFilter ListMusic Lock LockOpen Maximize Menu MessageCircle Minimize2 Monitor Music Music2 PanelLeft PanelRight Pause Play Repeat RotateCw Save Search Settings Settings2 SlidersHorizontal SlidersVertical Smartphone Star Sun Timer UserRound Volume Volume1 Volume2 VolumeX X ZoomIn HeartFill PlayFill PauseFill SkipBackFill SkipForwardFill SquareFill').split(' '))
for (const file of (await readdir('src')).filter(x => x.endsWith('.jsx'))) {
  const jsx = await readFile('src/' + file, 'utf8')
  for (const [, symbols] of jsx.matchAll(/import\s*\{([^}]+)\}\s*from .lucide-react./gs)) {
    for (const name of symbols.split(',').map(s => s.trim().split(' ')[0]).filter(Boolean)) requested.add(name)
  }
}
const names = [...requested].sort()
const root = 'crates/luma-ui/assets/'
await mkdir(root, { recursive: true })
const browser = await chromium.launch({ channel: process.env.PLAYWRIGHT_BROWSERS_PATH ? undefined : 'chrome', headless: true, args: ['--disable-background-networking'] })
try {
  for (const size of [16, 24, 36, 64]) {
    const cells = names.map(name => {
      const icon = icons[name.replace(/Fill$/, '')]
      if (!icon) throw Error(name)
      return renderToStaticMarkup(createElement(icon, {
        size, color: 'white', fill: name.endsWith('Fill') ? 'white' : 'none', strokeWidth: 1.85
      }))
    })
    const page = await browser.newPage({ viewport: { width: size * 12, height: size * Math.ceil(names.length / 12) } })
    await page.setContent('<style>body{display:grid;grid-template-columns:repeat(12,1fr);margin:0}</style>' + cells.join(''))
    await page.screenshot({path: root + 'icons-' + size + '.png', omitBackground: true})
    await page.close()
  }
  await writeFile(root + 'icons.txt', names.join('\n') + '\n')
  await copyFile('node_modules/lucide-react/LICENSE', root + 'LICENSE-Lucide.txt')
} finally {
  await browser.close()
}
