import {test} from 'node:test'
import assert from 'node:assert/strict'
import {mkdtempSync,mkdirSync,writeFileSync,readFileSync,rmSync} from 'node:fs'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {randomUUID} from 'node:crypto'
import {writeLitematic} from '../../../AZMinecraft/plugins/server-mcfallout/dist/litematic-write.js'
import {invoke} from './locations.mjs'
import {files} from './files.mjs'

test('workflow and binary dependency preflight, stale preview and restore',async t=>{
  const root=mkdtempSync(join(tmpdir(),'azsync-files-'))
  t.after(()=>rmSync(root,{recursive:true,force:true}))
  const vault=join(root,'shared'),recovery=join(root,'recovery')
  const dirs=['A','B'].map(n=>join(root,n))
  const [a,b]=dirs.map(dir=>{
    for(const kind of ['blueprints','workflows']) mkdirSync(join(dir,kind),{recursive:true})
    return files({dir,vault,recovery})
  })
  invoke({op:'init',vault,recovery,local:join(dirs[0],'state'),password:randomUUID()})
  const home='Home: {type: point, at: [1, 2, 3]}\n'
  const workflow='# 保留原文\nstart: a\nnodes:\n  a: {run: "!build House @Home"}\n'
  const bp=writeLitematic({format:'litematic',name:'House',author:'lab',description:'',regions:1,
    blocks:[{x:0,y:0,z:0,name:'stone',properties:{}}]},'House',0)
  const path=join(dirs[0],'workflows/Build.yaml')
  const output=join(dirs[1],'workflows/Build.yaml')
  const binary=join(dirs[0],'blueprints/House.litematic')
  writeFileSync(binary,'broken')
  await assert.rejects(a.capture('blueprints','House'),/invalid blueprint/)
  writeFileSync(binary,bp)
  writeFileSync(join(dirs[0],'locations.yaml'),home)
  writeFileSync(path,'start: [')
  await assert.rejects(a.capture('workflows','Build'),/invalid workflow/)
  writeFileSync(path,workflow)
  const first=await a.capture('workflows','Build')
  await a.capture('blueprints','House')
  a.sync()
  b.sync()
  const plan=b.preview('workflows','Build')
  assert.throws(()=>b.preview('workflows','../escape'),/invalid name/)
  await assert.rejects(b.apply(plan),/missing/)
  writeFileSync(join(dirs[1],'locations.yaml'),home)
  await assert.rejects(b.apply(plan),/blueprint/)
  await b.apply(b.preview('blueprints','House'))
  assert.deepEqual(readFileSync(join(dirs[1],'blueprints/House.litematic')),bp)
  await b.apply(plan)
  assert.equal(readFileSync(output,'utf8'),workflow)
  const old=b.preview('workflows','Build')
  writeFileSync(path,workflow+'# changed\n')
  const second=await a.capture('workflows','Build',[first])
  a.sync()
  b.sync()
  await assert.rejects(b.apply(old),/stale version/)
  await b.apply(b.preview('workflows','Build'))
  const restored=await b.restore(b.preview('workflows','Build'),first)
  assert.notEqual(first,restored)
  const next=b.preview('workflows','Build')
  assert.ok(next.versions.includes(second))
  await b.apply(next)
  assert.equal(readFileSync(output,'utf8'),workflow)
  writeFileSync(output,workflow+'# changed\n')
  await assert.rejects(b.apply(b.preview('workflows','Build')),/uncaptured/)
  writeFileSync(output,'# unsaved\n'+workflow)
  await assert.rejects(b.apply(b.preview('workflows','Build')),/uncaptured/)
})
