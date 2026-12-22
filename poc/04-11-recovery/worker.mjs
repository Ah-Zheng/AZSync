import { replica } from './replica.mjs'
import { once } from 'node:events'
const [root, device, mode, fault] = process.argv.slice(2)
const r = replica(root, device, point => {
  if (point === fault) process.kill(process.pid,'SIGKILL')
})
if (mode !== 'retry') r.edit(device)
await r.sync(mode === 'race' ? async () => {
  const release = once(process,'message')
  process.send('ready')
  await release
} : undefined)
r.close()
process.disconnect()
