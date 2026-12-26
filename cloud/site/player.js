// The page stays quiet until the visitor chooses to watch the film.
const panel = document.querySelector('#film')
const clip = panel.querySelector('video')
panel.addEventListener('beforetoggle', ({ newState }) => {
  if (newState === 'closed') {
    clip.pause()
    return
  }
  if (clip.ended) clip.currentTime = 0
  clip.play().catch(() => {
    // Native controls stay available when a browser requires a second gesture.
  })
})
