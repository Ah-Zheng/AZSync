import {mkdtempSync,rmSync,readFileSync,writeFileSync,readdirSync} from 'node:fs'
import {tmpdir} from 'node:os'
import assert from 'node:assert/strict'
import {createHash} from 'node:crypto'
const dir=mkdtempSync(tmpdir()+'/azbench-')
const data=Buffer.alloc(1024,1)
function measure(count,mode,scan) {
  const start=performance.now()
  const ids=scan?readdirSync(dir):[String(count-1)]
  let bytes=0
  for(const id of ids){
    const buf=readFileSync(dir+'/'+id)
    createHash('sha256').update(buf).digest()
    bytes+=buf.length
  }
  assert.equal(ids.length,scan?count:1)
  console.log(JSON.stringify({count,mode,list:Number(scan),reads:ids.length,bytes,ms:+(performance.now()-start).toFixed(2)}))
}
try {
  let n=0
  for(const count of [100,1000,10000]){
    while(n<count) writeFileSync(dir+'/'+n++,data)
    measure(count,'initial',true)
    writeFileSync(dir+'/'+(count-1),Buffer.alloc(1024,2))
    measure(count,'known-change',false)
    measure(count,'rescan',true)
  }
} finally {rmSync(dir,{recursive:true,force:true})}
