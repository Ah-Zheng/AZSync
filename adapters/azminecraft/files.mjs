// File adapter for the lab. Only explicit imports/exports, no watchers or execution.
import {readFileSync,writeFileSync,renameSync,unlinkSync,existsSync,lstatSync} from 'node:fs'
import {DatabaseSync} from 'node:sqlite'
import {join} from 'node:path'
import {createHash,randomUUID} from 'node:crypto'
import {parseWorkflow,isWorkflowName} from '../../../AZMinecraft/packages/core/dist/workflows.js'
import {blueprintConvertOf,MAX_BLUEPRINT_BYTES} from '../../../AZMinecraft/apps/runner/dist/blueprint-info.js'
import {migrate} from '../../poc/12-13-data/adapter.mjs'
import {invoke} from './locations.mjs'

const digest=bytes=>createHash('sha256').update(bytes).digest('hex')
const blueprintPattern=/^[\p{L}\p{N}_-]{1,64}$/u
function target(dir,kind,name) {
  if(kind!=='workflows'&&kind!=='blueprints') throw Error('unknown dataset')
  if(typeof name!=='string'||!(kind==='workflows'?isWorkflowName(name):blueprintPattern.test(name)))
    throw Error('invalid name')
  const parent=join(dir,kind)
  if(!lstatSync(parent).isDirectory()) throw Error('invalid directory')
  return join(parent,name+(kind==='workflows'?'.yaml':'.litematic'))
}
function read(path) {
  if(!existsSync(path)) return null
  const stat=lstatSync(path)
  if(!stat.isFile()||stat.size>MAX_BLUEPRINT_BYTES) throw Error('invalid file')
  return readFileSync(path)
}
function checkBlueprint(bytes,name) {
  if(!bytes?.length||bytes.length>MAX_BLUEPRINT_BYTES) throw Error('invalid blueprint length')
  const result=blueprintConvertOf(bytes,name)
  if(!result.ok||result.format!=='litematic') throw Error('invalid blueprint')
}
async function validate(dir,kind,name,bytes){
  if(kind==='blueprints') return checkBlueprint(bytes,name)
  const parsed=parseWorkflow(new TextDecoder('utf-8',{fatal:true}).decode(bytes))
  if(!parsed.ok) throw Error('invalid workflow')
  const {params={},nodes}=parsed.workflow.flow
  const places=[],blueprints=[]
  for(const param of Object.values(params)){
    if(param.default===undefined) continue
    if(param.type==='place') places.push(String(param.default).replace(/^@/,''))
    if(param.type==='blueprint') blueprints.push(String(param.default))
  }
  for(const {run} of Object.values(nodes)){
    if(!run) continue
    // Static references only. Commands are never invoked.
    for(const m of run.matchAll(/(?:^|\s)@([\p{L}\p{N}_-]+)/gu)) places.push(m[1])
    const build=/^!?build\s+([\p{L}\p{N}_-]+)(?:\s|$)/u.exec(run)
    if(build) blueprints.push(build[1])
  }
  if(places.length){
    const map=await migrate(read(join(dir,'locations.yaml'))?.toString('utf8'),'default')
    const known=new Set([...map.values()].map(p=>p.name.toLowerCase()))
    if(places.some(n=>!known.has(n.toLowerCase()))) throw Error('missing location')
  }
  for(const ref of blueprints) checkBlueprint(read(target(dir,'blueprints',ref)),ref)
}

export function files({dir,vault,recovery}){
  const run=(op,options={})=>invoke({op,vault,recovery,local:join(dir,'state'),...options})
  function checkout(record,value){
    const db=new DatabaseSync(join(dir,'gate.db'))
    try {
      db.exec('PRAGMA busy_timeout=5000; CREATE TABLE IF NOT EXISTS files(record TEXT PRIMARY KEY, digest TEXT NOT NULL)')
      if(value!==undefined) db.prepare('INSERT OR REPLACE INTO files VALUES(?,?)').run(record,value)
      return db.prepare('SELECT digest FROM files WHERE record=?').get(record)?.digest
    } finally {db.close()}
  }
  function current(kind,name){
    const path=target(dir,kind,name)
    const before=read(path)
    return {record:kind+'/'+name,path,before,baseline:before?digest(before):null}
  }
  return {
    async capture(kind,name,expected=[]){
      const {record,before}=current(kind,name)
      if(!before) throw Error('missing file')
      await validate(dir,kind,name,before)
      const value=JSON.stringify({digest:digest(before),length:before.length,bytes:before.toString('base64')})
      const status=run('status',{record})
      const id=status.heads.length===1 && status.history.some(v=>v.head&&v.value===value)
        ? status.heads[0] : run('put',{record,value,expected}).created
      checkout(record,digest(before))
      return id
    },
    preview(kind,name){
      const {record,baseline}=current(kind,name)
      const {heads,history}=run('status',{record})
      return {kind,name,baseline,heads,versions:history.map(v=>v.id)}
    },
    async apply(plan){
      const {kind,name}=plan
      const {record,path,baseline}=current(kind,name)
      if(baseline!==plan.baseline) throw Error('stale file')
      const {heads,history}=run('status',{record})
      if(heads.length!==1||heads[0]!==plan.heads[0]||plan.heads.length!==1) throw Error('conflict or stale version')
      const item=history.find(v=>v.head)
      if(!item.value) throw Error('explicit deletion required')
      const value=JSON.parse(item.value)
      const bytes=Buffer.from(value.bytes,'base64')
      if(bytes.length!==value.length||digest(bytes)!==value.digest) throw Error('integrity')
      await validate(dir,kind,name,bytes)
      if(baseline===value.digest) {
        checkout(record,baseline)
        return false
      }
      // Untracked or modified local bytes must be captured before replacement.
      if(baseline!==null&&checkout(record)!==baseline)
        throw Error('uncaptured local change')
      const temp=path+'.'+randomUUID()+'.next'
      writeFileSync(temp,bytes,{flag:'wx',mode:0o600,flush:true})
      try {
        if(current(kind,name).baseline!==baseline) throw Error('stale file')
        renameSync(temp,path)
      } finally { if(existsSync(temp)) unlinkSync(temp) }
      checkout(record,value.digest)
      return true
    },
    async restore(plan,version){
      const {record,baseline}=current(plan.kind,plan.name)
      if(plan.baseline!==baseline||!plan.versions.includes(version)) throw Error('stale restore')
      if(baseline!==null&&checkout(record)!==baseline) throw Error('uncaptured local change')
      const selected=run('status',{record}).history.find(v=>v.id===version)
      if(!selected?.value) throw Error('invalid restore version')
      const value=JSON.parse(selected.value)
      const bytes=Buffer.from(value.bytes,'base64')
      if(bytes.length!==value.length||digest(bytes)!==value.digest) throw Error('integrity')
      await validate(dir,plan.kind,plan.name,bytes)
      return run('restore' ,{record,expected:plan.heads,version}).created
    },
    sync(){return run('sync')}
  }
}
