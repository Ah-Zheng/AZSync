// Experimental adapter for isolated test directories. All writers must share gate.db.
import {DatabaseSync} from 'node:sqlite'
import {spawnSync} from 'node:child_process'
import {createHash,randomUUID} from 'node:crypto'
import {readFileSync,writeFileSync,renameSync,unlinkSync,existsSync,lstatSync} from 'node:fs'
import {join,resolve} from 'node:path'
import {createRequire} from 'node:module'
import {fileURLToPath} from 'node:url'
import {isDeepStrictEqual} from 'node:util'
import {migrate} from '../../poc/12-13-data/adapter.mjs'

const {parseDocument,stringify,Document}=createRequire(new URL('../../../AZMinecraft/packages/core/package.json',import.meta.url))('yaml')
const binary=fileURLToPath(new URL('../../target/debug/azsync-engine'+(process.platform==='win32'?'.exe':''),import.meta.url))
const hash=text=>createHash('sha256').update(text).digest('hex')
const profile='default'
const prefix='location/'
const namePattern=/^[^\s@.]{1,24}$/u

export function invoke(request) {
  const result=spawnSync(binary,[],{input:JSON.stringify(request),encoding:'utf8',maxBuffer:64*1024*1024})
  if(result.status!==0) throw Error(result.stderr?.trim()||'engine unavailable')
  return JSON.parse(result.stdout)
}

function validateName(name) {
  if(typeof name!=='string'||!namePattern.test(name)||['__proto__','constructor','prototype'].includes(name))
    throw Error('invalid name')
}

async function parse(text) {
  if(text===null) return new Map()
  const places=await migrate(text,profile)
  for(const {name} of places.values()) validateName(name)
  return places
}

async function decode(id,text) {
  if(text===null) throw Error('tombstone requires explicit review')
  const value=JSON.parse(text)
  validateName(value.name)
  const map=await parse(stringify({[value.name]:value.place}))
  if(!isDeepStrictEqual(map.get(id),value)) throw Error('invalid location or identity')
  return value
}

// Local checkout metadata keeps exact expected heads. Never infer deletions from a scan.
export async function syncLocations({dir,vault,recovery,offline=false,beforeApply}) {
  const path=join(dir,'locations.yaml')
  const read=()=>{
    if(!existsSync(path)) return null
    if(!lstatSync(path).isFile()) throw Error('unsafe path')
    return readFileSync(path,'utf8')
  }
  const replace=(old,next)=>{
    if(read()!==old) throw Error('stale YAML')
    if(old===next) return
    const temp=path+'.'+randomUUID()+'.next'
    writeFileSync(temp,next,{flag:'wx',mode:0o600,flush:true})
    try {
      if(read()!==old) throw Error('stale YAML')
      renameSync(temp,path)
    } finally { if(existsSync(temp)) unlinkSync(temp) }
  }
  const local=resolve(dir,'state')
  const run=(op,options={})=>invoke({local,vault,recovery,op,...options})
  const db=new DatabaseSync(join(dir,'gate.db'))
  try {
    db.exec(`PRAGMA busy_timeout=5000;
        CREATE TABLE IF NOT EXISTS checkout(id INTEGER PRIMARY KEY, data TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS applying(id INTEGER PRIMARY KEY, oldhash TEXT, newhash TEXT, baseline TEXT);
        BEGIN IMMEDIATE`)
    const remember=baseline=>db.prepare('INSERT OR REPLACE INTO checkout VALUES (1,?)').run(baseline)
    const intent=db.prepare('SELECT * FROM applying').get()
    const before=read()
    const fingerprint=text=>hash(JSON.stringify(text))
    if(intent) {
      if(fingerprint(before)===intent.newhash) remember(intent.baseline)
      else if(fingerprint(before)!==intent.oldhash) throw Error('external edit during recovery')
      db.exec('DELETE FROM applying')
    }
    const row=db.prepare('SELECT data FROM checkout WHERE id=1').get()
    const base=JSON.parse(row?.data||'{}')
    const places=await parse(before)
    if(Object.keys(base).some(id=>!places.has(id))) throw Error('missing or renamed location requires review')
    if(!existsSync(join(local,'vault-v1'))) {
      if(offline) throw Error('first connection requires shared folder')
      run('sync')
    }
    const next={...base}
    for(const [id,item] of places) {
      const record=prefix+id
      const value=JSON.stringify(item)
      if(base[id]?.hash===hash(value)) continue
      const status=run('status',{record})
      const same=status.history.find(v=>v.head&&v.value===value)
      if(status.heads.length>1) throw Error('unresolved location conflict')
      // Reconcile a crash after a local engine edit but before checkout commit.
      const head=same?.id??run('put',{record,value,expected:base[id]?[base[id].head]:[]}).created
      next[id]={hash:hash(value),head}
    }
    remember(JSON.stringify(next))
    db.exec('COMMIT; BEGIN IMMEDIATE')
    if(offline) return {queued:run('status').queued}
    const state=run('sync')
    const doc=before===null?new Document({}):parseDocument(before)
    const conflicts=[]
    let updates=0
    for(const record of state.records.filter(r=>r.startsWith(prefix))) {
      const id=record.slice(prefix.length)
      const {heads,history}=run('status',{record})
      if(heads.length!==1) {
        conflicts.push(record)
        continue
      }
      const value=history.find(v=>v.head).value
      const item=await decode(id,value)
      const old=places.get(id)
      if(old && old.name!==item.name) throw Error('rename requires reference review')
      if(!isDeepStrictEqual(old,item)) {
        if(old) {
          const fields=doc.get(old.name,true)
          if(!fields?.set) throw Error('unsupported YAML node')
          for(const key of Object.keys(old.place)) if(!(key in item.place)) fields.delete(key)
          for(const [key,v] of Object.entries(item.place)) fields.set(key,v)
        } else doc.set(item.name,item.place)
        updates++
      }
      next[id]={head:heads[0],hash:hash(value)}
    }
    if(conflicts.length) return {conflicts,updates:0}
    const after=updates?String(doc):before
    const verified=await parse(after)
    for(const [id,meta] of Object.entries(next)) {
      if(!verified.has(id)||hash(JSON.stringify(verified.get(id)))!==meta.hash) throw Error('round-trip mismatch')
    }
    if(beforeApply) await beforeApply()
    if(read()!==before) throw Error('stale YAML')
    const baseline=JSON.stringify(next)
    db.prepare('INSERT INTO applying VALUES(1,?,?,?)').run(fingerprint(before),fingerprint(after),baseline)
    db.exec('COMMIT; BEGIN IMMEDIATE')
    if(db.prepare('SELECT newhash FROM applying').get()?.newhash!==fingerprint(after)) throw Error('another writer completed')
    replace(before,after)
    remember(baseline)
    db.exec('DELETE FROM applying; COMMIT')
    return {conflicts,updates,verified:state.verified}
  } finally { db.close() }
}
