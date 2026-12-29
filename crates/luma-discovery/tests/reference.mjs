// Optional migration oracle only. No account, media, storage or network access.
import * as sense from '../../../src/sense.mjs'
import * as mix from '../../../src/mix.mjs'
import * as discovery from '../../../src/discoveryPlan.mjs'
import * as audio from '../../../src/soundPlan.mjs'
import * as analysis from '../../../src/analysis.mjs'
import * as library from '../../../src/library.mjs'
import * as files from '../../../src/fileRules.mjs'
import { readFileSync } from 'node:fs'

const now = +new Date(2027,11,31,23,45)
const tests = []
async function sample(name,args,original) {
  try { tests.push({name,args,value:await original()}) }
  catch(e) { tests.push({name,args,error:e.message}) }
}
const reference=readFileSync(new URL('../../../scripts/check-sense.mjs', import.meta.url),'utf8')
const queries=new Set(['', 'Полтора часа без рэпа', 'облака «Ёлка»', 'Без повторов за 7 дней',
  'До 0:15', 'No other people', '108 bpm and 92 bpm', 'Песня для тренировки', 'Вечер от 70 до 95 BPM',
  'Workout for ninety-nine minutes', 'No repeats in the previous seven days', 'Только любимые на 2 ч',
  'Подбери на 2 часа без поп и рэпа', 'Forty-two minutes rock by day', 'Запись'.repeat(31)])
for(const match of reference.matchAll(/(?:parse|plan)\('([^']*)'|^  \['([^']+)', '([^']+)'\],/gmu)){
  for(const query of match.slice(1)) if(query!==undefined)queries.add(query)
}
for(const query of queries) {
  const args=[{...sense.initialSense,query},{},now]
  await sample('parseSense',args,()=>sense.parseSense(...args))
}
const local=(i,extra={})=>({id:'local-'+i,file:String(i),title:'Title '+i,artist:'Band '+i,seconds:180,...extra})
const tracks=[local(1,{bpm:88,genre:'Jazz'}),local(2,{bpm:145,genre:'RAP'}),local(3,{bpm:84,genre:'Джаз'}),
  local(4),local(5),local(6,{file:'cloud-demo'}),local(7,{unavailable:true}),local(8,{seconds:0}),{id:'catalog'}]
const analysed={[analysis.marker(tracks[4])]:{bpm:120,first:12,last:174,intro:14,outro:170}}
for (const query of ['Тренировка от 110 до 150 BPM', 'Джаз на 15 минут', 'No rap or jazz','Для работы на 7 минут',
  'Из любимых без повторов','Из любимых','No repeats in the last week', 'Из любимых за 1 минуту','Джаз до 85 BPM']){
  for(const settings of [{},{rate:1.5,fade:3},{trimLong:true,privateMode:true,adaptiveTransition:true}]){
    const args={input:{...sense.initialSense,query},files:tracks,analyses:analysed,settings,
      likedIds:['local-1','local-3'],journal:[{...tracks[0],at:now-100,skipped:true}],random:0.1,now}
    await sample('planSense',[args],()=>sense.planSense({...args,likedIds:new Set(args.likedIds),random:()=>0.1}))
  }
}

const random=(seed)=>()=>((seed=(Math.imul(1664525,seed)+1013904223)>>>0)/4294967296)
const rand=random(100)
for(let i=0;i<60;i++){
  const pool=Array.from({length:35},(_,n)=>local(n,{artist:'A'+(n%4),seconds:10+Math.round(rand()*500),
    bpm:50+Math.round(rand()*135),albumId:n%6}))
  const settings={trimLong:i%3===0,fade:3,gapless:i%2===0,rate:[0.8,1,1.25][i%3],adaptiveTransition:i%6===0}
  const minutes=[1,5,8,15,28,40][i%6]
  const opts={settings,nearest:i%2===0}
  await sample('timedMix',[pool,minutes,{seed:12+i},opts],()=>mix.timedMix(pool,minutes,random(12+i),opts))
  const replan=[{end:now+minutes*60000,pool:pool.slice(8)},pool.slice(0,8),2,settings,{},100,220,now]
  await sample('replan',replan,()=>mix.replan(...replan))
}

for(const settings of [{},{trimLong:true,fade:4},{skipSilence:true,slowed:true},{adaptiveTransition:true,rate:1.5}]) {
  const args=[tracks,settings,analysed,12,0]
  await sample('secondsLeft',args,()=>mix.secondsLeft(...args))
  for(const t of tracks.slice(0,5)) {
    await sample('mediaWindow',[t,settings,analysed],()=>audio.mediaWindow(t,settings,analysed))
    await sample('transitionSeconds',[settings,tracks[4],t,analysed],()=>audio.transitionSeconds(settings,tracks[4],t,analysed))
  }
}
for(const opts of [{genre:'Jazz'},{mood:'Бодрое'},{minBpm:89,maxBpm:150},{recent:['local-1'],genre:'Jazz'}]) {
  await sample('filterMix',[tracks,opts,analysed],()=>mix.filterMix(tracks,{...opts,recent:new Set(opts.recent)},analysed))
}
for(const text of ['Только джаз ночью', 'для работы', 'метал для тренировки', 'MYSTERY TEXT', 'русский поп дождь танцы']) {
  await sample('describe',[text],()=>library.describe(text))
}
for(const rule of [{term:'band 1'},{mode:'local'},{mode:'explicit'},{mode:'clean'},{mode:'quality',duration:4}]) {
  const quality={'local-1':'FLAC · Lossless'}
  await sample('smart',[tracks,rule,quality],()=>library.smart(tracks,rule,quality))
}
const index=await files.indexFiles([...tracks,tracks[0],tracks[4]])
await sample('indexFiles',[[...tracks,tracks[0],tracks[4]]],()=>index)
for(const category of ['tags','all','duplicates','artwork']) {
  const rule={category,query:'title'}
  await sample('selectFiles',[index,rule],()=>files.selectFiles(index,rule))
}
for(const version of ['Live', 'Clean','Original Version','Club Remix']) {
  const t={...tracks[0],version}
  await sample('discoveryKey',[t],()=>discovery.discoveryKey(t))
}
for(const [sec,data] of [[10,{}],[500,{}],[200,{}],[180,{first:68,last:177}],[180,{first:0,last:42}]]){
  await sample('previewStart',[sec,data],()=>discovery.previewStart(sec,data))
}
process.stdout.write(JSON.stringify(tests))
