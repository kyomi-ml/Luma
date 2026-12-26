import { writeFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
for (const [file, hash] of Object.entries({
  'config.json': '',
  'tokenizer_config.json': '',
  'tokenizer.json': '',
  'onnx/encoder_model_quantized.onnx': '97f28d8295d231b7da721ded06fa8c034787df2122cd8f85b904abdc4d15bd53',
  'onnx/decoder_model_quantized.onnx': '7e4e602c31130176b086cd4bf31d6d08d44a6a367617e910870e0ea3e5408574',
})) {
  const r = await fetch(
    'https://huggingface.co/Xenova/opus-mt-en-ru/resolve/e050376e960175e8ddc5cff85025dc8436cddd68/' + file,
  )
  if (!r.ok) throw Error(String(r.status))
  const data = Buffer.from(await r.arrayBuffer())
  if (hash && createHash('sha256').update(data).digest('hex') !== hash) throw Error('checksum')
  writeFileSync('models/' + file.split('/').pop(), data)
  console.log(file, data.length)
}
