// Only this in-memory profile is accessible. No native host or network.
export function installSettingsBridge(language) {
  const account = { uid: '123', name: 'Test' }
  window.remoteCalls = []
  const state = {
    settings: { language, updates: false, originals: false },
    volume: 0,
    queue: [
      {
        id: '21',
        title: 'After Midnight',
        artist: 'Silver Tide',
        seconds: 33,
        cover: location.origin + '/icon.png',
      },
    ],
    position: 0,
    journal: Array.from({ length: 456 }, (_, i) => ({
      title: 'Private title ' + (i % 68),
      artist: 'Private artist',
      at: Date.now() - i * i * 12000,
    })),
  }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, payload) {
        if (method === 'export_replay') {
          window.replayBytes = payload
          return true
        }
        const { name, args } = payload
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            return { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [], account }
          case 'account':
            return account
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, args[0].value)
            return
          case 'playlists':
            return { items: [] }
          case 'chart':
          case 'favorites':
            return []
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'device':
            return { id: 'test', name: 'Test' }
          case 'remoteStatus':
            return { addresses: [], current: null }
          case 'stream':
            return { url: location.origin + '/fixture.wav', tag: 'Wave' }
          case 'listenSummary':
            return { ms: 1998560000 }
          case 'yandexFiles': {
            const { epoch, request } = args[0]
            window.remoteCalls.push([name, epoch, request.op, request.destination])
            if (request.op === 'files') return { files: [], uncertain: false }
            throw Error('Unexpected Yandex operation')
          }
          case 'cloud':
            window.remoteCalls.push([name])
            throw Error('Unexpected sync operation')
          default:
            return null
        }
      },
    },
  }
}
