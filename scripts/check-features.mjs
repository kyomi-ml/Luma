import assert from 'node:assert/strict'
import {analyse,marker,note,sequence} from '../src/analysis.mjs'
import {preferences} from '../src/preferences.mjs'
import {newest,phone,checkVersion} from '../desktop/phone.mjs'
import {Dpapi} from '@primno/dpapi'
const data=new Float32Array(10000*6)
for(let i=10000;i<50000;i+=5000)data[i]=.8
const info=analyse(data,10000)
assert.equal(info.bpm,120)
assert.ok(info.first>.8&&info.first<1&&info.last<5)
assert(!('peaks' in info))
const silence=analyse(new Float32Array(3000),10000)
assert.equal(silence.key,null)
assert.equal(silence.bpm,0)
assert.equal(note(21),'Am')
const a=[{id:'one'},{id:'two'},{id:'three'}]
assert.deepEqual(sequence(a,Object.fromEntries(a.map((t,i)=>[marker(t),{key:[0,6,7][i],bpm:100}]))),[a[0],a[2],a[1]])
assert(!('center' in preferences({ waveform: true, stage: 'Караоке' }, { bands: 12, gains: Array(12).fill(0) }, 100)))
const safe=preferences({account:'test',secret:'test',outputs:{id:'test'},repo:'test',quality:'best',rate:1},{gains:Array(12).fill(0),bands:12,pitch:2,private:'test'},0)
assert(!JSON.stringify(safe).includes('test'))
assert.throws(()=>preferences({}, {bands:6,gains:[99]},0))
assert.equal(newest(['0.5.0','0.12.0','0.6.1']),'0.12.0')
await assert.rejects(checkVersion('../bad/../'))
const sample=Buffer.from('nosociety local fixture')
const protectedBytes=Dpapi.protectData(sample,null,'CurrentUser')
assert(!Buffer.from(protectedBytes).includes(sample))
assert.deepEqual(Buffer.from(Dpapi.unprotectData(protectedBytes,null,'CurrentUser')),sample)
const events=[]
const remote=phone((...args)=>events.push(args),()=>['127.0.0.1'])
try{
 await assert.rejects(remote.actions.remote('0.0.0.0'))
 const url=new URL(await remote.actions.remote('127.0.0.1'))
 assert.equal((await fetch(url)).status,200)
 assert.equal((await fetch(url.origin+'/next',{method:'POST'})).status,403)
 const request={method:'POST',headers:{'X-Player':url.hash.slice(1)}}
 assert.equal((await fetch(url.origin+'/next',request)).status,204)
 assert.equal((await fetch(url.origin+'/next',request)).status,429)
 assert.equal((await fetch(url.origin+'/other',request)).status,403)
 assert.deepEqual(events,[['control','next']])
 await remote.actions.remote(null)
 assert.equal(remote.actions.remoteStatus().current,null)
}finally{remote.close()}
console.log('PASS analysis, ordering, retired controls, portable preferences, updates, DPAPI, local controller')
