import {test} from 'node:test'
import assert from 'node:assert/strict'
import {randomBytes, scryptSync, createCipheriv, createDecipheriv} from 'node:crypto'
import {spawnSync} from 'node:child_process'

const key = () => randomBytes(32)
function seal(k, context, bytes, iv=randomBytes(12)) {
  const cipher = createCipheriv('aes-256-gcm',k,iv)
  cipher.setAAD(Buffer.from(context))
  const data = Buffer.concat([cipher.update(bytes),cipher.final(),cipher.getAuthTag()])
  return {iv,data}
}
function open(k,context,{iv,data}) {
  const cipher = createDecipheriv('aes-256-gcm',k,iv)
  cipher.setAAD(Buffer.from(context))
  cipher.setAuthTag(data.subarray(-16))
  return Buffer.concat([cipher.update(data.subarray(0,-16)),cipher.final()])
}
test('Rust ring and Node AES-GCM fixture agree, corruption rejected',()=>{
  const run = (mode,input) => spawnSync('target/debug/azsync-crypto-probe',[mode],{input})
  const bytes = Buffer.from('測試')
  const context = 'fixture/app/profile/locations/1'
  const k = Buffer.alloc(32,7)
  const box = seal(k,context,bytes,Buffer.alloc(12,3))
  assert.deepEqual(run('seal',bytes).stdout,box.data)
  assert.deepEqual(run('open',box.data).stdout,bytes)
  assert.throws(()=>open(k,context+'x',box))
  box.data[0] ^= 1
  assert.equal(run('open',box.data).status,1)
  assert.throws(()=>open(k,context,box))
})
test('password rewrap and blank-device recovery',()=>{
  const salt = randomBytes(16)
  const derive = password => scryptSync(password,salt,32)
  const master = key(), recovery = key(), app = key()
  const personal = seal(derive('fixture'),'password',master)
  const backup = seal(recovery,'recovery',master)
  const wrapped = seal(master,'app',app)
  const file = seal(app,'locations',Buffer.from('home'))
  const read = m => open(open(m,'app',wrapped),'locations',file).toString()
  assert.throws(()=>open(derive('wrong'),'password',personal))
  assert.equal(read(open(recovery,'recovery',backup)),'home')
  const changed = seal(derive('changed'),'password',open(derive('fixture'),'password',personal))
  assert.equal(read(open(derive('changed'),'password',changed)),'home')
  assert.throws(()=>open(derive('fixture'),'password',changed))
})
test('old master defeats app-only rotation, new root with independent device grant protects future data',()=>{
  const old = key(), fresh = key(), next = key(), allowed = key(), revoked = key()
  const history = seal(old,'epoch1',Buffer.from('past'))
  const unsafe = seal(old,'app2',next)
  assert.deepEqual(open(old,'app2',unsafe),next)
  // Separate scenario. Do not reuse any data key exposed in the negative control.
  const app = key()
  const grant = seal(allowed,'grant2',fresh)
  const wrapped = seal(fresh,'app2',app)
  const past = seal(fresh,'history',old)
  const current = seal(app,'epoch2',Buffer.from('future'))
  assert.throws(()=>open(revoked,'grant2',grant))
  assert.throws(()=>open(old,'app2',wrapped))
  assert.throws(()=>open(old,'epoch2',current))
  const master = open(allowed,'grant2',grant)
  assert.equal(open(open(master,'history',past),'epoch1',history).toString(),'past')
  assert.equal(open(open(master,'app2',wrapped),'epoch2',current).toString(),'future')
})
