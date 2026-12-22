import {DatabaseSync} from 'node:sqlite'
import {readFileSync,writeFileSync,renameSync,existsSync} from 'node:fs'
import {createHash} from 'node:crypto'
import {createRequire} from 'node:module'
import {loadLocations,referencedLocations} from '../../../AZMinecraft/packages/core/dist/locations.js'
const {parseDocument} = createRequire(new URL('../../../AZMinecraft/packages/core/package.json',import.meta.url))('yaml')

export async function migrate(text,profile) {
  if (!text?.trim()) throw Error('missing')
  const result = await loadLocations({read:async()=>text},{error(){}})
  if (!result.ok) throw Error('invalid')
  const map = new Map()
  for (const [name,place] of result.places) {
    const id = createHash('sha256').update(JSON.stringify([profile,name.toLowerCase()])).digest('hex')
    if (map.has(id)) throw Error('collision')
    map.set(id,{name,place})
  }
  return map
}
export function rename(map,id,name,args) {
  if (referencedLocations(args).includes(map.get(id).name.toLowerCase())) throw Error('in use')
  if ([...map].some(([k,p])=>k!==id && p.name.toLowerCase()===name.toLowerCase())) throw Error('collision')
  map.get(id).name=name
}

// Cooperating writers serialize on SQLite. The committed intent outlives a killed writer.
export async function write(dir, expected, name, fault) {
  const path = dir+'/locations.yaml'
  const db = new DatabaseSync(dir+'/gate.db')
  db.exec('PRAGMA busy_timeout=5000; CREATE TABLE IF NOT EXISTS journal(before TEXT,after TEXT); BEGIN IMMEDIATE')
  const read = ()=>existsSync(path)?readFileSync(path,'utf8'):null
  const replace = bytes=>{
    writeFileSync(path+'.next',bytes,{flush:true})
    renameSync(path+'.next',path)
  }
  try {
    const intent = db.prepare('SELECT * FROM journal').get()
    if (intent) {
      if (read()===intent.before) replace(intent.after)
      if (read()!==intent.after) throw Error('conflicting external update')
      db.exec('DELETE FROM journal; COMMIT; BEGIN IMMEDIATE')
    }
    if (!name) return
    const before = read()
    if (before!==expected) throw Error('stale')
    const map = await migrate(before,'default')
    const rows = [...map.values()].map(p=>[p.name,p.place])
    if (rows.some(([n])=>n.toLowerCase()===name.toLowerCase())) throw Error('collision')
    const doc = parseDocument(before)
    doc.set(name,{type:'point',at:[1,2,3]})
    const after = String(doc)
    await migrate(after,'default')
    db.prepare('INSERT INTO journal VALUES (?,?)').run(before,after)
    db.exec('COMMIT; BEGIN IMMEDIATE')
    if (fault==='before') process.kill(process.pid,'SIGKILL')
    // Another writer may already have replayed this intent and advanced.
    if (!db.prepare('SELECT 1 FROM journal WHERE before=? AND after=?').get(before,after)) return
    if (read()!==before) throw Error('conflicting external update')
    replace(after)
    if (fault==='after') process.kill(process.pid,'SIGKILL')
    db.exec('DELETE FROM journal; COMMIT')
  } finally { db.close() }
}
