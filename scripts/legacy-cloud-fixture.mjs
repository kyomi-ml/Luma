// Exercise the pre-migration upload protocol against the server in compatibility tests only.
// The shipping desktop client never posts audio to noctlume.
import { createReadStream } from 'node:fs'
import { createPersonalCloud as createClient } from '../desktop/cloud-client.mjs'

const MiB = 1024 ** 2
const requireValue = (ok, message = 'Invalid upload') => {
  if (!ok) throw Error(message)
}

export function createPersonalCloud(options) {
  return createClient({
    ...options,
    library: {
      upload: async ({ uid, path, id, size, q, signal, send, current }) => {
        const init = await send(
          uid,
          '/uploads',
          'POST',
          { id, size, title: q.title, artist: q.artist, seconds: q.seconds },
          {},
          signal,
        )
        if (!init.complete) {
          let offset = init.offset
          requireValue(Number.isSafeInteger(offset) && offset >= 0 && offset < size)
          const input = createReadStream(path, { signal, start: offset, highWaterMark: 4 * MiB })
          for await (const block of input) {
            requireValue(block.length <= 4 * MiB && current() === uid)
            const reply = await send(
              uid,
              '/uploads/' + id,
              'PATCH',
              block,
              { 'Upload-Offset': String(offset) },
              signal,
            )
            offset += block.length
            requireValue(reply.offset === offset && (offset !== size || reply.complete))
          }
          requireValue(offset === size, 'Передача прервана. Нажмите «Продолжить».')
        }
        return { id }
      },
    },
  })
}
