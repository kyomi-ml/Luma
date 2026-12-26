const ort = require('onnxruntime-node')
const fs = require('node:fs')
const path = require('node:path')
const folder = path.join(__dirname, 'models')
const { resolveModel } = require('./models.mjs')
const location = { root: __dirname, data: process.env.NOCTLUME_MODELS_DATA || __dirname }
const load = async (name) =>
  ort.InferenceSession.create(await resolveModel(location, name + '.onnx'), {
    executionProviders: ['cpu'],
    intraOpNumThreads: 3,
    interOpNumThreads: 1,
    logSeverityLevel: 3,
  })
let demucs, translator
async function split(data) {
  demucs ??= await load('htdemucs')
  const samples = new ort.Tensor('float32', data, [1, 2, 343980])
  const result = await demucs.run({ mix: samples })
  const floats = result.stems.data
  const out = new Int16Array(floats.length)
  for (let i = 0; i < out.length; i++)
    out[i] = Math.max(-32767, Math.min(32767, Math.round(floats[i] * 32767)))
  result.stems.dispose()
  return out
}
async function prepare() {
  const { Tokenizer } = require('@huggingface/tokenizers')
  const json = (n) => JSON.parse(fs.readFileSync(path.join(folder, n + '.json'), 'utf8'))
  const tk = new Tokenizer(json('tokenizer'), json('tokenizer_config'))
  const encoder = await load('encoder_model_quantized'),
    decoder = await load('decoder_model_quantized')
  const tensor = (a) => new ort.Tensor('int64', BigInt64Array.from(a, BigInt), [1, a.length])
  return async (line) => {
    if (!/[a-z]/i.test(line)) return line
    const ids = tk.encode(line).ids.slice(0, 100)
    const mask = tensor(ids.map(() => 1))
    const enc = await encoder.run({ input_ids: tensor(ids), attention_mask: mask })
    const out = [62517]
    for (let i = 0; i < Math.min(72, ids.length * 2 + 10); i++) {
      const { logits } = await decoder.run(
        {
          encoder_attention_mask: mask,
          input_ids: tensor(out),
          encoder_hidden_states: enc.last_hidden_state,
        },
        ['logits'],
      )
      const v = logits.data.subarray(-62518)
      let best = 0
      for (let j = 1; j < 62517; j++) if (v[j] > v[best]) best = j
      logits.dispose()
      if (!best) break
      out.push(best)
      if (out.length >= 6 && out.slice(-5).every((n) => n === best)) break
    }
    enc.last_hidden_state.dispose()
    return tk.decode(out.slice(1), { skip_special_tokens: true }).trim()
  }
}
async function run({ kind, data }) {
  if (kind === 'split') return split(data)
  translator ??= await prepare()
  return translator(data)
}
if (process.parentPort)
  process.parentPort.on('message', async ({ data }) => {
    try {
      process.parentPort.postMessage({ result: await run(data) })
    } catch {
      process.parentPort.postMessage({ error: true })
    }
  })
if (process.send) {
  process.on('message', async (msg) => {
    try {
      process.send({ result: await run(msg) })
    } catch {
      process.send({ error: true })
    }
  })
  process.once('disconnect', () => process.exit(0))
}
module.exports = { run }
