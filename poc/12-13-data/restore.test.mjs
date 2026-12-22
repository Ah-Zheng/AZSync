import {test} from 'node:test'
import assert from 'node:assert/strict'
import {createHash} from 'node:crypto'
const hash = data=>createHash('sha256').update(data).digest('hex')
class Dataset {
  versions=[]
  objects=new Map()
  heads=new Map()
  snapshots=[]
  change(name,value,base=this.heads.get(name)){
    if(base!==this.heads.get(name)) throw Error('offline conflict')
    if(value===undefined) throw Error('missing input')
    const ref=value===null?null:hash(value)
    if(ref) this.objects.set(ref,value)
    const id=this.versions.push({ref,base})-1
    this.heads.set(name,id)
  }
  snapshot(){
    const copy = new Map(this.heads)
    this.snapshots.push(copy)
    return copy
  }
  read(id){
    const {ref}=this.versions[id]
    if(ref===null) return null
    const value=this.objects.get(ref)
    if(value===undefined || hash(value)!==ref) throw Error('missing or invalid')
    return value
  }
  restore(target,confirmed=false){
    const staged=new Map()
    for(const id of this.heads.values()) this.read(id)
    for(const [name,id] of target) staged.set(name,this.read(id))
    for(const name of this.heads.keys()) if(!target.has(name)) staged.set(name,null)
    const deletes=[...staged].filter(([n,v])=>v===null && this.heads.has(n) && this.read(this.heads.get(n))!==null)
    if(deletes.length && !confirmed) throw Error('preview required')
    const before=this.snapshot()
    for(const [name,value] of staged) this.change(name,value)
    return before
  }
}
test('missing input is not deletion, explicit tombstone blocks offline resurrection',()=>{
  const d=new Dataset()
  d.change('a','one')
  assert.throws(()=>d.change('a',undefined),/missing/)
  d.change('a',null)
  assert.throws(()=>d.change('a','edited',0),/conflict/)
  assert.equal(d.read(d.heads.get('a')),null)
  d.change('a',d.read(0))
  assert.equal(d.read(2),'one')
  assert.equal(d.versions[2].base,1)
})
test('snapshot preflight prevents partial restore and enables undo as new versions',()=>{
  const d=new Dataset()
  d.change('workflow','old')
  d.change('blueprint','binary')
  const yesterday=d.snapshot()
  d.change('workflow','new')
  d.change('blueprint',null)
  d.change('extra','extra')
  d.objects.delete(hash('binary'))
  assert.throws(()=>d.restore(yesterday,true),/missing/)
  assert.equal(d.versions.length,5)
  d.objects.set(hash('binary'),'binary')
  assert.throws(()=>d.restore(yesterday),/preview/)
  const undo=d.restore(yesterday,true)
  assert.equal(d.read(d.heads.get('workflow')),'old')
  assert.equal(d.read(d.heads.get('blueprint')),'binary')
  d.restore(undo,true)
  assert.equal(d.read(d.heads.get('workflow')),'new')
  assert.equal(d.read(d.heads.get('blueprint')),null)
  assert.equal(d.read(d.heads.get('extra')),'extra')
  assert.equal(d.versions.length,11)
})
