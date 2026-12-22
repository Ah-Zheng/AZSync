import {test} from 'node:test'
import assert from 'node:assert/strict'
import {mkdtempSync,mkdirSync,writeFileSync,readFileSync,rmSync,renameSync,readdirSync} from 'node:fs'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {randomUUID} from 'node:crypto'
import {invoke,syncLocations} from './locations.mjs'
import {migrate} from '../../poc/12-13-data/adapter.mjs'

function setup(t){
  const root=mkdtempSync(join(tmpdir(),'azsync-minecraft-'))
  t.after(()=>rmSync(root,{recursive:true,force:true}))
  const vault=join(root,'shared'),recovery=join(root,'recovery')
  const dir=d=>join(root,d)
  for(const d of ['A','B','C']) mkdirSync(dir(d))
  invoke({op:'init',vault,recovery,local:join(dir('A'),'state'),password:randomUUID()})
  const file=d=>join(dir(d),'locations.yaml')
  return {vault,file,read:d=>readFileSync(file(d),'utf8'),write:(d,text)=>writeFileSync(file(d),text),
    sync:(d,options={})=>syncLocations({dir:dir(d),vault,recovery,...options})}
}
const home='# 保留註解\n主倉庫: {id: legacy, type: point, at: [1, 2, 3]}\n'
const point=(name,x)=>name+': {type: point, at: ['+x+', 2, 3]}\n'

test('replace disconnected YAML with verified merge, then preserve conflicts',async t=>{
  const {vault,read,write,sync}=setup(t)
  write('A',home)
  await sync('A')
  await sync('B')
  renameSync(vault,vault+'-off')
  write('A',read('A')+point('熔爐',4))
  write('B',read('B')+'\n'+point('刷怪塔',5))
  assert.equal((await sync('A',{offline:true})).queued,1)
  assert.equal((await sync('B',{offline:true})).queued,1)
  renameSync(vault+'-off',vault)
  await sync('A')
  await sync('B')
  await sync('A')
  await sync('C')
  for(const d of ['A','B','C']) assert.equal((await migrate(read(d),'default')).size,3)
  assert.match(read('A'),/保留註解/)
  assert.match(read('A'),/id: legacy/)
  assert.equal((await sync('B')).updates,0)
  assert.equal(readdirSync(join(vault,'objects')).length,3)
  for(const d of ['A','B']){
    write(d,read(d).replace(/\b1\b/,d==='A'?'11':'22'))
    await sync(d,{offline:true})
  }
  const old=read('C')
  await sync('A')
  assert.equal((await sync('B')).conflicts.length,1)
  assert.equal((await sync('C')).conflicts.length,1)
  assert.equal(read('C'),old)
  assert.equal(readdirSync(join(vault,'objects')).length,5)
})

test('local deletion, invalid input and stale writes never erase locations',async t=>{
  const {file,read,write,sync}=setup(t)
  write('A',home)
  await sync('A')
  await sync('B')
  rmSync(file('B'))
  await assert.rejects(sync('B'),/missing/)
  write('B','bad: [')
  await assert.rejects(sync('B'),/invalid/)
  write('B',point('主倉庫',1))
  write('A',home.replace('[1,','[6,'))
  await sync('A')
  const external=point('主倉庫',9)
  await assert.rejects(sync('B',{beforeApply:()=>write('B',external)}),/stale/)
  assert.equal(read('B'),external)
  await assert.rejects(sync('B'),/Stale/)
})
