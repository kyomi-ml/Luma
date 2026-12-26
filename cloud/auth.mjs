import { randomBytes, randomInt, timingSafeEqual } from 'node:crypto'
import { digest } from './store.mjs'
import { check, fields, Problem, SESSION, ACCOUNT, text } from './input.mjs'

const nonce = () => randomBytes(32).toString('base64url')
const AUTH_TIMEOUT = 10 * 60 * 1000
const expired = () => new Problem(410, 'expired', 'Вход истёк. Запросите новый код в приложении.')

async function yandex(fetchImpl, url, options) {
  try {
    const response = await fetchImpl(url, {
      ...options,
      signal: AbortSignal.timeout(10000),
      redirect: 'error',
    })
    if (!response.ok) throw Error()
    return await response.json()
  } catch {
    throw new Problem(502, 'identity', 'Не удалось подтвердить Яндекс ID. Повторите вход.')
  }
}
function escapeHtml(value) {
  return value.replace(
    /[&<>"']/g,
    (char) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[char],
  )
}

export function page(body) {
  return (
    '<!doctype html><html lang="ru"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">' +
    '<title>noctlume · Облако</title><style>body{margin:0;min-height:100vh;display:grid;place-items:center;background:radial-gradient(ellipse at top,#252525,#070707 75%);font:16px/1.5 system-ui;color:#eee}main{max-width:min(86vw,410px);overflow-wrap:anywhere;padding:24px}h1{font-size:30px;letter-spacing:-.03em}p{color:#ccc}button,input{box-sizing:border-box;font:inherit;width:100%;border-radius:24px;padding:12px 18px;margin:6px 0;border:1px solid #444}input{background:#121212;color:white;letter-spacing:.24em}button{background:#eee;color:#161616;cursor:pointer;font-weight:600}</style><main><strong>noctlume</strong>' +
    body +
    '</main></html>'
  )
}

export function authorization({ store, origin, clientId, clientSecret, fetchImpl = fetch }) {
  const sessions = new Map()
  const pending = new Map()
  const approvals = new Map()
  const callback = origin + '/api/v1/auth/callback'
  const cookie = (value, ttl) =>
    'noctlumeLogin=' +
    value +
    '; Max-Age=' +
    ttl +
    '; Path=/api/v1/auth; HttpOnly; SameSite=Lax' +
    (origin.startsWith('https:') ? '; Secure' : '')
  function forget(item) {
    sessions.delete(item.key)
    pending.delete(item.state)
    if (item.cookie) approvals.delete(item.cookie)
  }
  function prune() {
    for (const entry of sessions.values()) if (entry.expires <= store.now()) forget(entry)
  }
  function start(body) {
    fields(body, ['name'])
    const name = text(body.name ?? 'Компьютер', 128, true)
    check(clientId && clientSecret, 503, 'no_oauth', 'На сервере не настроен Яндекс ID.')
    prune()
    check(sessions.size < 256, 429, 'busy', 'Слишком много попыток входа. Повторите позже.')
    const state = nonce(),
      ticket = nonce(),
      verifier = nonce()
    const userCode = String(randomInt(1000000)).padStart(6, '0')
    const entry = {
      name,
      state,
      key: digest(ticket),
      code: digest(userCode),
      verifier,
      expires: store.now() + AUTH_TIMEOUT,
      attempts: 0,
    }
    pending.set(state, entry)
    sessions.set(entry.key, entry)
    const params = new URLSearchParams({
      response_type: 'code',
      client_id: clientId,
      scope: 'login:info',
      redirect_uri: callback,
      state,
      code_challenge: Buffer.from(digest(verifier), 'hex').toString('base64url'),
      code_challenge_method: 'S256',
      force_confirm: 'yes',
    })
    return { ticket, userCode, url: 'https://oauth.yandex.ru/authorize?' + params }
  }
  async function exchange(params) {
    prune()
    const entry = pending.get(params.get('state'))
    if (!entry) throw expired()
    pending.delete(entry.state)
    try {
      const code = params.get('code')
      check(
        !params.has('error') && code && code.length <= 2048,
        403,
        'denied',
        'Вход отменён. Вернитесь в плеер.',
      )
      const auth = Buffer.from(clientId + ':' + clientSecret).toString('base64')
      const grant = await yandex(fetchImpl, 'https://oauth.yandex.ru/token', {
        method: 'POST',
        headers: { Authorization: 'Basic ' + auth, 'Content-Type': 'application/x-www-form-urlencoded' },
        body: new URLSearchParams({ grant_type: 'authorization_code', code, code_verifier: entry.verifier }),
      })
      const valid = typeof grant.access_token === 'string' && grant.access_token.length > 0
      check(valid, 502, 'identity', 'Яндекс ID не подтвердил вход.')
      const profile = await yandex(fetchImpl, 'https://login.yandex.ru/info?format=json', {
        headers: { Authorization: 'OAuth ' + grant.access_token },
      })
      check(
        typeof profile.id === 'string' && ACCOUNT.test(profile.id) && profile.client_id === clientId,
        403,
        'identity',
        'Яндекс ID не соответствует приложению.',
      )
      if (entry.expires <= store.now() || !sessions.has(entry.key)) throw expired()
      entry.account = {
        id: profile.id,
        name: text(profile.display_name || profile.login || 'Яндекс', 256, true),
      }
      const proof = nonce()
      entry.cookie = digest(proof)
      approvals.set(entry.cookie, entry)
      return cookie(proof, 600)
    } catch (e) {
      forget(entry)
      throw e
    }
  }
  function approval(raw) {
    prune()
    const proof = /(?:^|; *)noctlumeLogin=([\w-]{43})(?:;|$)/.exec(raw ?? '')?.[1]
    const entry = proof && approvals.get(digest(proof))
    if (!entry) throw expired()
    return entry
  }
  function form(header) {
    const entry = approval(header)
    return page(
      '<h1>Подключение компьютера</h1><p>Яндекс ID · ' +
        escapeHtml(entry.account.name) +
        '<br>Устройство · ' +
        escapeHtml(entry.name) +
        '</p>' +
        '<form method="post" action="/api/v1/auth/confirm"><label>Код с экрана плеера<input name="code" pattern="[0-9]{6}" maxlength="6" inputmode="numeric" autocomplete="off" required autofocus></label>' +
        '<button type="submit">Подтвердить устройство</button></form><p>Введите код только из своего плеера. Не вводите код, который вам прислал другой человек.</p>',
    )
  }
  function approve(header, code) {
    const entry = approval(header)
    if (
      !code ||
      !/^\d{6}$/.test(code) ||
      !timingSafeEqual(Buffer.from(entry.code), Buffer.from(digest(code)))
    ) {
      if (++entry.attempts >= 5) forget(entry)
      throw new Problem(403, 'code', 'Неверный код. Вернитесь назад или начните вход заново.')
    }
    entry.approved = true
    approvals.delete(entry.cookie)
    return cookie('', 0)
  }
  function poll(body) {
    fields(body, ['ticket', 'invite', 'confirm'])
    check(typeof body.ticket === 'string' && SESSION.test(body.ticket))
    prune()
    const entry = sessions.get(digest(body.ticket))
    if (!entry) throw expired()
    if (!entry.approved) return { state: 'pending' }
    const account = entry.account
    const required = store.needsInvite(account.id)
    if (required && !body.invite) return { state: 'invite', account }
    if (!required && body.confirm !== true) return { state: 'confirm', account }
    if (body.invite !== undefined) text(body.invite, 128, true)
    try {
      const result = store.activate(account, entry.name, body.invite)
      forget(entry)
      return result
    } catch (error) {
      if (++entry.attempts >= 5) forget(entry)
      throw error
    }
  }
  return { start, poll, exchange, form, approve, prune }
}
