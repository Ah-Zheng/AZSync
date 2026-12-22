import {test} from 'node:test'
import assert from 'node:assert/strict'
import {mkdtempSync,mkdirSync,writeFileSync,readFileSync,rmSync,readdirSync} from 'node:fs'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {randomUUID} from 'node:crypto'
import {writeLitematic} from '../../../AZMinecraft/plugins/server-mcfallout/dist/litematic-write.js'
import {invoke,syncLocations} from './locations.mjs'
import {files} from './files.mjs'

test('blank device restores locations, blueprint, workflow from one encrypted collection without secrets',async t=>{
  const root=mkdtempSync(join(tmpdir(),'azsync-restore-'))
  t.after(()=>rmSync(root,{recursive:true,force:true}))
  const vault=join(root,'cloud'),recovery=join(root,'key')
  const [src,dst]=['old','new'].map(device=>{
    const dir=join(root,device)
    for(const name of ['workflows','blueprints']) mkdirSync(join(dir,name),{recursive:true})
    return {dir,vault,recovery}
  })
  invoke({op:'init',local:join(src.dir,'state'),vault,recovery,password:randomUUID()})
  writeFileSync(join(src.dir,'locations.yaml'),'Station: {type: point, at: [10, 20, 30]}\n')
  writeFileSync(join(src.dir,'.env'),'NEVER_UPLOAD=DO_NOT_COPY')
  const binary=writeLitematic({format:'litematic',name:'Gate',author:'lab',description:'',regions:1,
    blocks:[{x:0,y:0,z:0,name:'stone',properties:{}}]},'Gate',0)
  writeFileSync(join(src.dir,'blueprints/Gate.litematic'),binary)
  const task='start: first\nnodes:\n  first: {run: "!build Gate @Station"}\n'
  writeFileSync(join(src.dir,'workflows/Build.yaml'),task)
  await syncLocations({...src,offline:true})
  const source=files(src)
  await source.capture('blueprints','Gate')
  await source.capture('workflows','Build')
  assert.equal(source.sync().verified,3)
  const ids=()=>readdirSync(join(vault,'objects')).sort()
  const before=ids()
  assert.equal(before.length,3)
  for(const id of before){
    assert.match(id,/^[a-f0-9]{64}$/)
    const bytes=readFileSync(join(vault,'objects',id))
    for(const text of ['Station','Gate','DO_NOT_COPY','!build']) assert.equal(bytes.includes(text),false)
  }
  const receiver=files(dst)
  await syncLocations(dst)
  const workflow=receiver.preview('workflows','Build')
  await assert.rejects(receiver.apply(workflow),/blueprint/)
  await receiver.apply(receiver.preview('blueprints','Gate'))
  await receiver.apply(workflow)
  assert.match(readFileSync(join(dst.dir,'locations.yaml'),'utf8'),/Station/)
  assert.deepEqual(readFileSync(join(dst.dir,'blueprints/Gate.litematic')),binary)
  assert.equal(readFileSync(join(dst.dir,'workflows/Build.yaml'),'utf8'),task)
  assert.ok(!readdirSync(dst.dir).includes('.env'))
  assert.equal((await syncLocations(dst)).updates,0)
  assert.equal(await receiver.apply(workflow).catch(e=>e.message),'stale file')
  assert.equal(await receiver.apply(receiver.preview('workflows','Build')),false)
  assert.deepEqual(ids(),before)
})
