// One record, one writer per device. SQLite is local only.
import { DatabaseSync } from 'node:sqlite'
import { createHash, randomUUID } from 'node:crypto'
import { mkdirSync, writeFileSync, readFileSync, linkSync, unlinkSync, readdirSync } from 'node:fs'
import { join } from 'node:path'

const digest = bytes => createHash('sha256').update(bytes).digest('hex')
const valid = id => typeof id === 'string' && /^[a-f0-9]{64}$/.test(id)
function check(ok) {
  if (!ok) throw Error('invalid or incomplete history')
}

export function replica(root, device, checkpoint = () => {}) {
  const cloud = join(root, 'cloud')
  for (const dir of ['objects', 'commits', 'staging'])
    mkdirSync(join(cloud, dir), {recursive:true})
  const db = new DatabaseSync(join(root, device + '.sqlite'))
  db.exec(`
    PRAGMA synchronous=FULL;
    CREATE TABLE IF NOT EXISTS edits(id TEXT PRIMARY KEY, body TEXT, value TEXT);
    CREATE TABLE IF NOT EXISTS pending(id TEXT PRIMARY KEY);
    CREATE TABLE IF NOT EXISTS applied(id TEXT PRIMARY KEY, body TEXT, value TEXT);
    CREATE TABLE IF NOT EXISTS seen(id TEXT PRIMARY KEY);
    CREATE TABLE IF NOT EXISTS inbox(id TEXT PRIMARY KEY);
  `)
  const rows = sql => db.prepare(sql).all()
  const run = (sql, ...args) => db.prepare(sql).run(...args)
  function transaction(fn) {
    db.exec('BEGIN IMMEDIATE')
    try {
      fn()
      db.exec('COMMIT')
    } catch (e) {
      db.exec('ROLLBACK')
      throw e
    }
  }

  function heads() {
    const history = rows('SELECT * FROM applied UNION SELECT * FROM edits ORDER BY id')
    const parents = new Set(history.flatMap(r => JSON.parse(r.body).parents))
    return history.filter(r => !parents.has(r.id)).map(({id,value}) => ({id,value}))
  }

  function edit(value, resolve = false) {
    const parents = heads().map(h => h.id)
    if (parents.length > 1 && !resolve) throw Error('manual resolution required')
    const body = JSON.stringify({parents, device, nonce:randomUUID(), object:digest(value)})
    // Durable app-side journal survives a crash before outbox creation.
    run('INSERT INTO edits VALUES (?,?,?)', digest(body), body, value)
    checkpoint('local')
  }

  function publish(dir, id, bytes) {
    const dest = join(cloud, dir, id)
    const tmp = join(cloud, 'staging', randomUUID())
    writeFileSync(tmp, bytes, {flag:'wx', flush:true})
    try {
      linkSync(tmp, dest)
    } catch (e) {
      if (e.code !== 'EEXIST') throw e
      if (!readFileSync(dest).equals(Buffer.from(bytes))) throw Error('immutable object mismatch')
    } finally {
      unlinkSync(tmp)
    }
  }

  async function sync(beforePublish = async () => {}) {
    db.exec('INSERT OR IGNORE INTO pending SELECT id FROM edits')
    checkpoint('queued')
    // edits are inserted in causal order. Ancestors publish first.
    for (const {id,body,value} of rows('SELECT edits.* FROM edits JOIN pending USING(id) ORDER BY edits.rowid')) {
      publish('objects', JSON.parse(body).object, value)
      checkpoint('object')
      await beforePublish()
      publish('commits', id, body)
      checkpoint('published')
    }

    // A set of processed IDs models progress without relying on directory order.
    const discovered = readdirSync(join(cloud, 'commits'))
    checkpoint('received')
    transaction(() => {
      for (const id of discovered) {
        check(valid(id))
        run('INSERT OR IGNORE INTO inbox SELECT ? WHERE NOT EXISTS (SELECT 1 FROM seen WHERE id=?)', id,id)
      }
    })
    checkpoint('inbox')
    const done = new Set(rows('SELECT id FROM applied').map(r => r.id))
    const visiting = new Set()
    const batch = []
    function visit(id) {
      if (done.has(id)) return
      check(valid(id) && !visiting.has(id))
      visiting.add(id)
      const body = readFileSync(join(cloud,'commits',id),'utf8')
      check(digest(body) === id)
      const {parents,object} = JSON.parse(body)
      check(Array.isArray(parents) && valid(object))
      for (const parent of parents) visit(parent)
      const value = readFileSync(join(cloud,'objects',object),'utf8')
      check(digest(value) === object)
      batch.push([id,body,value])
      done.add(id)
      visiting.delete(id)
    }
    for (const {id} of rows('SELECT id FROM inbox')) visit(id)
    transaction(() => {
      for (const record of batch) {
        run('INSERT INTO applied VALUES (?,?,?)', ...record)
        checkpoint('partial')
      }
      checkpoint('applied')
      for (const [id] of batch) {
        run('INSERT INTO seen VALUES (?)',id)
        for (const table of ['inbox','pending','edits']) run('DELETE FROM '+table+' WHERE id=?',id)
      }
      checkpoint('progress')
    })
    checkpoint('committed')
  }

  function state() {
    const ids = table => rows('SELECT id FROM '+table+' ORDER BY id').map(r => r.id)
    return {heads:heads(), applied:ids('applied'), seen:ids('seen'), pending:ids('pending'),
      inbox:ids('inbox'), edits:ids('edits')}
  }
  return {edit,sync,state,close:()=>db.close()}
}
