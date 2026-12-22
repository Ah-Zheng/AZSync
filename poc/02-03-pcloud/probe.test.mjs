import {test} from 'node:test'
import assert from 'node:assert/strict'
import {authorize, callback, probe} from './probe.mjs'
const fragment = '#state=x&locationid=1&hostname=api.pcloud.com&token_type=bearer&access_token=fake'
const auth = callback(fragment, 'x')
test('public client, US and EU', () => {
  const url = new URL(authorize('demo', 'https://example.org/', 'x'))
  assert.equal(url.searchParams.get('state'), 'x')
  assert.equal(url.searchParams.has('client_secret'), false)
  assert.equal(auth.host, 'api.pcloud.com')
  assert.equal(callback(fragment.replace('=1','=2').replace('=api','=eapi'),'x').host, 'eapi.pcloud.com')
})
test('cancel, replay without state, mismatch, duplicates and foreign endpoint', () => {
  for (const [input, state] of [['#state=x&error=access_denied','x'],[fragment,null],[fragment,'y'],
    [fragment+'&state=x','x'],[fragment.replace('=1','=2'),'x'],[fragment.replace('.com','.com.example'),'x']])
    assert.throws(() => callback(input,state))
})
test('no write without opt-in, successful listing and empty folder', async () => {
  for (const [write, contents] of [[false,[]],[true,[{}]],[true,null]]) {
    const methods = []
    await probe(auth,'12',write,()=>{}, async url => {
      methods.push(new URL(url).pathname)
      return Response.json({result:0,diffid:1,metadata:{contents}})
    })
    assert.deepEqual(methods,['/diff','/listfolder'])
  }
  await assert.rejects(probe(auth,'0',true,()=>{}))
})
test('mock round trip with fresh event and no token on download', async () => {
  const lines = []
  let fixture
  await probe(auth,'12',true,line=>lines.push(line),async (url,opts) => {
    const path = new URL(url).pathname
    if (path === '/fixture') {
      assert.equal(opts.body,undefined)
      return new Response(fixture)
    }
    assert.equal(opts.body.get('auth'),'fake')
    if (path === '/uploadfile') fixture = await opts.body.get('file').text()
    return Response.json({result:0,diffid:1,entries:[{metadata:{fileid:42}}],
      metadata:path==='/uploadfile'?[{fileid:42}]:{contents:[]},hosts:['test.pcloud.com'],path:'/fixture'})
  })
  assert.ok(lines.includes('download verified'))
  assert.ok(lines.includes('event seen'))
  assert.ok(!lines.join().includes('fake'))
})
test('transport failure is redacted', async () => {
  const lines = []
  await probe(auth,'12',true,line=>lines.push(line),async()=>{throw Error('fake')})
  assert.equal(lines.length,2)
  assert.ok(lines.every(line=>line.includes('failed') && !line.includes('fake')))
})
