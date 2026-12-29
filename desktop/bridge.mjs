import { presence } from './discord.mjs'
export { presence }

export function helpers({ send }) {
  const rpc = presence(undefined, { notify: (info) => send?.('discord-status', info) })
  return {
    cleanup() {
      rpc.close()
    },
    actions: {
      presence: rpc.publish,
    },
  }
}
