import assert from 'node:assert/strict'

export function assertEnglishCloudCopy(copy) {
  // The private playlist keeps its actual Yandex Music name in both locales.
  const destination = 'private “noctlume · Мои файлы” playlist'
  assert.ok(copy.includes(destination), 'Show the exact playlist name in the upload disclosure')
  assert.doesNotMatch(copy.replace(destination, ''), /[А-Яа-яЁё]/)
}
