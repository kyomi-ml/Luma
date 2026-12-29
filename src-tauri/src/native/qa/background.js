// Only injected into the QA executable, on its tagged disposable profile.
window.__lumaTestLibrary = () => {
  localStorage.setItem('history', JSON.stringify([{id:'previous-1',title:'Прежний профиль',at:10}]))
  localStorage.setItem('volume','0.28')
}
window.__lumaTestBackground = async (owner, marker) => {
  if (owner !== 1 || marker !== 'ce7bde01-0123-4567-a898-e4012b9328f5') throw Error('unrecognized fixture')
  const canvas = document.createElement('canvas')
  canvas.width = 480
  canvas.height = 360
  const context = canvas.getContext('2d')
  context.fillStyle = '#303030'
  context.fillRect(0,0,480,360)
  const blob = await new Promise(resolve => canvas.toBlob(resolve, 'image/webp'))
  await new Promise((resolve,reject) => {
    const req = indexedDB.open('noctlume-appearance',1)
    req.onupgradeneeded = () => req.result.createObjectStore('materials')
    req.onerror = reject
    req.onsuccess = () => {
      const db = req.result
      const tx = db.transaction('materials','readwrite')
      tx.objectStore('materials').add({marker, blob, video:false, pixels:Array(1024).fill(48)},String(owner))
      tx.oncomplete = () => { db.close(); resolve() }
      tx.onabort = reject
    }
  })
}
