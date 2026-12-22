import {test} from 'node:test'
import assert from 'node:assert/strict'
import {mkdtempSync,rmSync,readFileSync,writeFileSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {fork} from 'node:child_process'
import {once} from 'node:events'
import {migrate,rename,write} from './adapter.mjs'
const base='Home: {type: point, at: [1, 2, 3], id: legacy}\n'
function fixture(t){
  const dir=mkdtempSync(tmpdir()+'/az-adapter-')
  t.after(()=>rmSync(dir,{recursive:true,force:true}))
  const path=dir+'/locations.yaml'
  writeFileSync(path,base)
  return {dir,path,read:()=>readFileSync(path,'utf8')}
}
const child=(...args)=>once(fork(new URL('./writer.mjs',import.meta.url),args),'exit')
test('legacy parser strips id, migration scoped by profile, rename checks references',async()=>{
  const m=await migrate(base,'A')
  const id=[...m.keys()][0]
  assert.equal(m.get(id).place.id,undefined)
  assert.ok((await migrate(base,'A')).has(id))
  assert.ok(!(await migrate(base,'B')).has(id))
  assert.throws(()=>rename(m,id,'new',['@HOME']),/in use/)
  rename(m,id,'new',[])
  assert.equal(m.get(id).name,'new')
  await assert.rejects(migrate(base+base.replace('Home','home'),'A'),/collision/)
  for(const bad of [undefined,'',base.replace('1, 2','1')]) await assert.rejects(migrate(bad,'A'))
})
test('two processes detect stale baseline and retry',async t=>{
  const {dir,read}=fixture(t)
  const names=['倉庫','刷怪塔']
  const results=await Promise.all(names.map(n=>child(dir,base,n)))
  const codes=results.map(r=>r[0])
  assert.deepEqual([...codes].sort(),[0,10])
  await write(dir,read(),names[codes.indexOf(10)])
  assert.equal((await migrate(read(),'A')).size,3)
  assert.match(read(),/id: legacy/)
})
for(const point of ['before','after']) test('recover '+point+' file replacement',async t=>{
  const {dir,read}=fixture(t)
  assert.equal((await child(dir,base,'added',point))[1],'SIGKILL')
  await write(dir)
  await write(dir)
  assert.equal((await migrate(read(),'A')).size,2)
})
test('external edit after crash is preserved',async t=>{
  const {dir,path,read}=fixture(t)
  assert.equal((await child(dir,base,'added','after'))[1],'SIGKILL')
  const external=base.replace('Home','External')
  writeFileSync(path,external)
  await assert.rejects(write(dir),/conflict/)
  assert.equal(read(),external)
})
