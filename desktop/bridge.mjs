import { wasapi } from './wasapi.mjs'
import { direct } from './direct.mjs'
import { presence } from './discord.mjs'
export { presence }

export function helpers({ root, send, files = {} }) {
  const audio = wasapi(root, send)
  const native = direct(root, files, send)
  const rpc = presence(undefined, { notify: (info) => send?.('discord-status', info) })
  return {
    stopDirect: native.shutdown,
    cleanup() {
      native.shutdown()
      audio.stop()
      rpc.close()
    },
    actions: {
      presence: rpc.publish,
      directStart(...args) {
        if (audio.active()) throw Error('Сначала верните обычный вывод.')
        return native.start(...args)
      },
      directControl: native.control,
      directStop: (session) => native.stop(session),
      exclusive(rate) {
        if (rate && native.active()) throw Error('Сначала остановите WASAPI Direct.')
        return audio.exclusive(rate)
      },
      pcm: audio.pcm,
    },
  }
}
