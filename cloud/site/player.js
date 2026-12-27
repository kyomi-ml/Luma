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

document.addEventListener('visibilitychange', () => {
  if (document.hidden) clip.pause()
})
const fallback = panel.querySelector('.film-fallback')
clip.addEventListener('error', () => {
  fallback.hidden = false
})
clip.addEventListener('playing', () => {
  fallback.hidden = true
})

// Each translation sits next to its Russian fallback in the document.
const switcher = document.querySelector('.language')
const fields = []
for (const [source, target] of [
  ['data-en', null],
  ['data-en-label', 'aria-label'],
  ['data-en-alt', 'alt'],
  ['data-en-content', 'content'],
]) {
  for (const element of document.querySelectorAll('[' + source + ']')) {
    const ru = target ? element.getAttribute(target) : element.textContent
    fields.push({ element, target, ru, en: element.getAttribute(source) })
  }
}
function setLanguage(language) {
  document.documentElement.lang = language
  for (const field of fields) {
    if (field.target) field.element.setAttribute(field.target, field[language])
    else field.element.textContent = field[language]
  }
  const english = language === 'en'
  switcher.lang = english ? 'ru' : 'en'
  switcher.textContent = english ? 'RU' : 'EN'
  switcher.setAttribute('aria-label', english ? 'Переключить на русский' : 'Switch to English')
}
if (switcher) {
  const languageKey = 'noctlume.site.language'
  try {
    if (localStorage.getItem(languageKey) === 'en') setLanguage('en')
  } catch {
    // Storage may be disabled. The switch still works for the current page.
  }
  switcher.addEventListener('click', () => {
    setLanguage(document.documentElement.lang === 'ru' ? 'en' : 'ru')
    try {
      localStorage.setItem(languageKey, document.documentElement.lang)
    } catch {
      // Saving a preference is optional.
    }
  })
  switcher.hidden = false
}
