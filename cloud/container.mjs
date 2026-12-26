// Container entry point only. The standalone service keeps its loopback listener.
import { config, createCloud } from './server.mjs'
import { readFileSync } from 'node:fs'

process.umask(0o077)
const options = config()
if (process.env.NOCTLUME_CLIENT_SECRET_FILE)
  options.clientSecret = readFileSync(process.env.NOCTLUME_CLIENT_SECRET_FILE, 'utf8').trim()
const app = createCloud(options)
process.once('SIGINT', app.close)
process.once('SIGTERM', app.close)
app.server.listen(options.port, '0.0.0.0', () => {
  if (!options.clientId || !options.clientSecret) console.warn('Вход отключён до настройки Яндекс ID.')
  console.log('noctlume cloud · ' + options.port)
})
