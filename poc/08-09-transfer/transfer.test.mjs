import {test} from 'node:test'
import assert from 'node:assert/strict'
import {spawnSync} from 'node:child_process'
import {randomBytes} from 'node:crypto'
import {tmpdir} from 'node:os'
import {mkdtempSync,writeFileSync,rmSync,readFileSync,existsSync} from 'node:fs'
test('16 MiB interruption, verified resume, repeat and corruption repair',t=>{
  const dir=mkdtempSync(tmpdir()+'/aztransfer-')
  t.after(()=>rmSync(dir,{recursive:true,force:true}))
  const size=1024*1024
  const source=randomBytes(16*size)
  writeFileSync(dir+'/source',source)
  const run=(...args)=>spawnSync(process.execPath,[import.meta.dirname+'/transfer.mjs',dir,...args])
  assert.equal(run('kill').signal,'SIGKILL')
  assert.equal(existsSync(dir+'/manifest'),false)
  const bytes=()=>{
    const result=run()
    assert.equal(result.status,0)
    return Number(result.stdout.toString())
  }
  assert.equal(bytes(),9*size)
  assert.equal(bytes(),0)
  const {chunks}=JSON.parse(readFileSync(dir+'/manifest'))
  writeFileSync(dir+'/'+chunks[0],'bad')
  assert.equal(bytes(),size)
  assert.deepEqual(Buffer.concat(chunks.map(id=>readFileSync(dir+'/'+id))),source)
})
