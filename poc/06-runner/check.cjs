const assert = require('node:assert/strict')
const path = require('node:path')
const fs = require('node:fs')
const { execFileSync } = require('node:child_process')
const dir = process.pkg ? path.dirname(process.execPath) : path.resolve(__dirname, '../../target')
const cases = JSON.parse(fs.readFileSync(path.join(dir, 'cases.json')))
const plan = require(path.join(dir, 'azsync.node'))
assert.throws(() => plan(-1, 0, 0), TypeError)
const wasm = process.argv.includes('--wasm')
  ? new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync(path.join(dir, 'plan.wasm')))).exports
  : null
for (const [graph, local, remote, expected] of cases) {
  const args = [graph, local, remote]
  const output = execFileSync(path.join(dir, 'azsync-core'), args.map(String), { timeout: 5000 })
  assert.equal(Number(output.toString().trim()), expected)
  assert.equal(plan(...args), expected)
  if (wasm) assert.equal(wasm.plan(...args) >>> 0, expected)
}
console.log({node: process.version, packaged: !!process.pkg, cases: cases.length, wasm: !!wasm})
