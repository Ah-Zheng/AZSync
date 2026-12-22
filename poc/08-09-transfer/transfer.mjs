import {readFileSync,writeFileSync,existsSync,renameSync} from 'node:fs'
import {createHash} from 'node:crypto'
const [dir,fault]=process.argv.slice(2)
const hash=b=>createHash('sha256').update(b).digest('hex')
const source=readFileSync(dir+'/source')
const chunks=[]
let sent=0
for(let offset=0;offset<source.length;offset+=1024*1024){
  const block=source.subarray(offset,offset+1024*1024)
  const id=hash(block)
  const path=dir+'/'+id
  if(!existsSync(path)||hash(readFileSync(path))!==id){
    if(fault && chunks.length===7){
      writeFileSync(path+'.part',block.subarray(0,524288))
      process.kill(process.pid,'SIGKILL')
    }
    writeFileSync(path+'.part',block,{flush:true})
    renameSync(path+'.part',path)
    sent+=block.length
  }
  chunks.push(id)
}
const complete=Buffer.concat(chunks.map(id=>readFileSync(dir+'/'+id)))
if(hash(complete)!==hash(source)) throw Error('checksum')
writeFileSync(dir+'/manifest.tmp',JSON.stringify({chunks,digest:hash(source)}))
renameSync(dir+'/manifest.tmp',dir+'/manifest')
console.log(sent)
