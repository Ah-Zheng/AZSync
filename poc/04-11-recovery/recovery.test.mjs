import { test } from 'node:test'
import assert from 'node:assert/strict'
import { fork } from 'node:child_process'
import { mkdtempSync, readdirSync, rmSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { replica } from './replica.mjs'

function setup(t) {
  const root = mkdtempSync(join(tmpdir(),'azsync-'))
  t.after(()=>rmSync(root,{recursive:true,force:true}))
  return root
}
function worker(root, device, mode, fault='', ready=()=>{}) {
  return new Promise((resolve,reject)=>{
    const child = fork(new URL('./worker.mjs',import.meta.url),[root,device,mode,fault],{timeout:10000})
    child.on('message',msg=>{ if (msg === 'ready') ready(child) })
    child.on('error',reject)
    child.on('exit',(code,signal)=>{
      if (fault ? signal === 'SIGKILL' : code === 0) resolve()
      else reject(Error('unexpected exit '+code+' '+signal))
    })
  })
}
const files = (root,dir='commits') => readdirSync(join(root,'cloud',dir)).sort()
async function stable(root,device,values,count) {
  const r = replica(root,device)
  try {
    await r.sync()
    const s = r.state()
    assert.deepEqual(s.heads.map(h=>h.value).sort(),values)
    assert.equal(s.applied.length,count)
    assert.deepEqual(s.applied,files(root))
    assert.deepEqual(s.seen,s.applied)
    assert.deepEqual([...s.edits,...s.inbox,...s.pending],[])
    await r.sync()
    assert.deepEqual(r.state(),s)
    assert.deepEqual(files(root),s.applied)
  } finally { r.close() }
}

test('two publishers, third-party discovery, explicit merge and convergence',async t=>{
  const root = setup(t)
  await worker(root,'base','edit')
  for (const device of ['A','B']) await stable(root,device,['base'],1)
  const waiting = []
  function barrier(child) {
    waiting.push(child)
    if (waiting.length === 2) for (const c of waiting) c.send('publish')
  }
  await Promise.all(['A','B'].map(d=>worker(root,d,'race','',barrier)))
  assert.equal(waiting.length,2)
  await stable(root,'C',['A','B'],3)
  const c = replica(root,'C')
  const parents = c.state().heads.map(h=>h.id)
  assert.throws(()=>c.edit('silent overwrite'),/manual/)
  c.edit('merged',true)
  await c.sync()
  const id = c.state().heads[0].id
  assert.deepEqual(JSON.parse(readFileSync(join(root,'cloud','commits',id))).parents,parents)
  c.close()
  for (const d of ['A','B','C']) await stable(root,d,['merged'],4)
})

for (const fault of ['local','queued','object','published','received','inbox','partial','applied','progress','committed']) {
  test('SIGKILL at '+fault+' then resume',async t=>{
    const root = setup(t)
    await worker(root,'B','edit')
    await worker(root,'A','edit',fault)
    const a = replica(root,'A')
    const before = a.state()
    a.close()
    assert.deepEqual(before.seen,before.applied)
    assert.equal(before.seen.length,fault==='committed'?2:0)
    const saved = before.heads.find(h=>h.value==='A').id
    if (fault!=='committed') assert.deepEqual(before.edits,[saved])
    if (['inbox','partial','applied','progress'].includes(fault)) assert.equal(before.inbox.length,2)
    if (['local','queued','object'].includes(fault)) assert.equal(files(root).length,1)
    else assert.ok(files(root).includes(saved))
    await worker(root,'A','retry')
    assert.ok(files(root).includes(saved))
    assert.equal(files(root,'objects').length,2)
    for (const d of ['A','B','C']) await stable(root,d,['A','B'],2)
  })
}

test('missing or corrupt content never advances progress or overwrites local value',async t=>{
  const root = setup(t)
  await worker(root,'A','edit')
  const b = replica(root,'B')
  await b.sync()
  const original = b.state()
  b.close()
  await worker(root,'A','edit')
  const path = join(root,'cloud','objects',files(root,'objects')[0])
  const data = readFileSync(path)
  rmSync(path)
  const r = replica(root,'B')
  await assert.rejects(r.sync(),{code:'ENOENT'})
  writeFileSync(path,'corrupt')
  await assert.rejects(r.sync(),/invalid/)
  assert.deepEqual(r.state().seen,original.seen)
  assert.deepEqual(r.state().heads,original.heads)
  assert.equal(r.state().inbox.length,1)
  r.close()
  writeFileSync(path,data)
  await stable(root,'B',['A'],2)
})

test('unpublished content is invisible and a second offline edit retains ancestry',async t=>{
  const root = setup(t)
  await worker(root,'A','edit','object')
  await stable(root,'C',[],0)
  const a = replica(root,'A')
  const parent = a.state().heads[0].id
  a.edit('later')
  await a.sync()
  const tip = a.state().heads[0].id
  a.close()
  assert.deepEqual(JSON.parse(readFileSync(join(root,'cloud','commits',tip))).parents,[parent])
  await stable(root,'C',['later'],2)
})

test('retry rejects an occupied commit ID with different bytes',async t=>{
  const root = setup(t)
  await worker(root,'A','edit','published')
  const id = files(root)[0]
  const path = join(root,'cloud','commits',id)
  const saved = readFileSync(path)
  writeFileSync(path,'wrong')
  const a = replica(root,'A')
  await assert.rejects(a.sync(),/immutable/)
  assert.equal(readFileSync(path,'utf8'),'wrong')
  assert.deepEqual(a.state().pending,[id])
  assert.deepEqual(a.state().seen,[])
  a.close()
  writeFileSync(path,saved)
  await stable(root,'A',['A'],1)
})
