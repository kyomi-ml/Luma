import manifest from '../package.json' with { type: 'json' }
import { networkInterfaces } from 'node:os'
import { createServer } from 'node:http'
import { randomBytes } from 'node:crypto'
const html =
  '<!doctype html><html lang="ru"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Luma</title><style>body{background:radial-gradient(ellipse at 30% 0%,#373737,#090909 72%);color:white;display:grid;place-content:center;height:90dvh;text-align:center;font:17px system-ui}button{font-size:24px;color:white;background:linear-gradient(150deg,#ffffff33,#ffffff08);border:1px solid #ffffff40;border-radius:48px;width:78px;height:78px;margin:6px}p{color:#aaa}</style><h2>Luma</h2><section><button id="prev">❮</button><button id="toggle">Ⅱ / ▷</button><button id="next">❯</button></section><p>Пульт · Яндекс Музыка</p><script>const key=location.hash.slice(1);history.replaceState(null,"","/");document.onclick=async(e)=>{if(!e.target.id)return;try{const r=await fetch("/"+e.target.id,{method:"POST",headers:{"X-Player":key}});if(!r.ok)throw Error();document.querySelector("p").textContent="Готово"}catch{document.querySelector("p").textContent="Подключитесь заново"}}</script></html>'
export function addresses() {
  return Object.entries(networkInterfaces())
    .filter(([k]) => /^(wi-?fi|ethernet|беспроводная сеть|подключение по локальной сети)( \d+)?$/i.test(k))
    .flatMap(([, rows]) =>
      rows
        .filter(
          (r) =>
            !r.internal &&
            r.family === 'IPv4' &&
            /^(192\.168\.|10\.|172\.(1[6-9]|2\d|3[01])\.)/.test(r.address),
        )
        .map((r) => r.address),
    )
}
export function phone(send, available = addresses) {
  let server,
    timer,
    current = null
  function close() {
    clearTimeout(timer)
    server?.close()
    server?.closeAllConnections()
    server = null
    current = null
  }
  return {
    close,
    actions: {
      remoteStatus() {
        return { addresses: available(), current }
      },
      async remote(ip) {
        close()
        if (!ip) return null
        if (!available().includes(ip)) throw Error('Выберите Wi-Fi или Ethernet с локальным адресом')
        const token = randomBytes(24).toString('base64url')
        let last = 0
        const srv = (server = createServer((req, res) => {
          const end = (code, text = '') => {
            res.writeHead(code, {
              'Content-Type': 'text/html;charset=utf-8',
              'Cache-Control': 'no-store',
              'Referrer-Policy': 'no-referrer',
              'Content-Security-Policy':
                "default-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none'",
            })
            res.end(text)
          }
          if (!current || req.headers.host !== ip + ':' + srv.address().port) return end(403)
          if (req.method === 'GET' && req.url === '/') return end(200, html)
          if (
            req.method !== 'POST' ||
            req.headers['x-player'] !== token ||
            !/^\/(toggle|prev|next)$/.test(req.url)
          )
            return end(403)
          if (Date.now() - last < 250) return end(429)
          last = Date.now()
          send('control', req.url.slice(1))
          end(204)
        }))
        srv.maxConnections = 6
        await new Promise((ok, fail) => {
          srv.once('error', () => fail(Error('Не удалось открыть пульт')))
          srv.listen(0, ip, ok)
        })
        if (srv !== server) {
          srv.close()
          return null
        }
        current = 'http://' + ip + ':' + srv.address().port + '/#' + token
        timer = setTimeout(() => {
          close()
          send('remoteExpired')
        }, 3600000)
        return current
      },
    },
  }
}
export function newest(versions) {
  const parts = (v) => v.split('.').map(Number)
  return versions
    .filter((v) => /^\d{1,5}\.\d{1,5}\.\d{1,5}$/.test(v))
    .sort((a, b) => {
      const x = parts(a),
        y = parts(b)
      return y[0] - x[0] || y[1] - x[1] || y[2] - x[2]
    })[0]
}
const official = 'kyomi-ml/Luma'
const unavailable = 'Не удалось проверить обновления. Проверьте подключение к GitHub и повторите попытку.'
const incomplete = 'Установщик MSI ещё недоступен. Повторите проверку позже.'

async function publishedInstaller() {
  let response
  try {
    response = await fetch('https://api.github.com/repos/' + official + '/releases/latest', {
      headers: { Accept: 'application/vnd.github+json' },
      signal: AbortSignal.timeout(8000),
      redirect: 'error',
    })
  } catch {
    throw Error(unavailable)
  }
  if ([403, 429].includes(response.status))
    throw Error('Сервис GitHub временно ограничил запросы. Проверьте обновления позже.')
  if (!response.ok) throw Error(unavailable)
  const info = await response.json().catch(() => null)
  if (typeof info?.tag_name !== 'string') throw Error(unavailable)
  const latest = /^v((?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d{0,4}))$/.exec(info.tag_name)?.[1]
  if (!latest || info.draft !== false || info.prerelease !== false) throw Error(unavailable)
  const [major, minor, patch] = latest.split('.').map(Number)
  if (major > 255 || minor > 255 || patch > 65535) throw Error(unavailable)
  // During a staged rollout the installed build may be ahead of the public release.
  if (newest([manifest.version, latest]) !== latest) return { latest: manifest.version, update: false }
  const name = 'Luma-' + latest + '-x64.msi'
  const url = 'https://github.com/' + official + '/releases/download/v' + latest + '/' + name
  const asset = Array.isArray(info.assets) && info.assets.find((item) => item?.name === name)
  if (
    !asset || asset.state !== 'uploaded' || asset.browser_download_url !== url ||
    !Number.isSafeInteger(asset.size) || asset.size <= 0 ||
    typeof asset.digest !== 'string' || !/^sha256:[a-f0-9]{64}$/i.test(asset.digest)
  ) throw Error(incomplete)
  // Never send an external URL to the renderer. The host builds it from the exact MSI version.
  return { latest, update: latest !== manifest.version, size: asset.size, sha256: asset.digest.slice(7) }
}
let inFlight
export async function checkVersion(repo = official) {
  if (typeof repo !== 'string' || ![official.toLowerCase(), 'kyomi-ml/noctlume'].includes(repo.toLowerCase()))
    throw Error('Обновления доступны только из официального репозитория Luma.')
  return (inFlight ??= publishedInstaller().finally(() => { inFlight = null }))
}
