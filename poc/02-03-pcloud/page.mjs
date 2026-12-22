import {authorize, callback, probe} from './probe.mjs'
const el = id => document.getElementById(id)
const report = line => { el('output').textContent += line + '\n' }
const redirect = location.origin + location.pathname
const key = 'azsync-test-state'
let auth
if (location.hash || location.search) {
  const fragment = location.hash
  history.replaceState(null, '', redirect)
  const state = sessionStorage.getItem(key)
  sessionStorage.removeItem(key)
  try {
    auth = callback(fragment, state)
    report('授權回呼通過 ' + auth.host)
    el('run').disabled = false
  } catch { report('授權取消或回呼無效') }
}
el('login').onclick = () => {
  const state = crypto.randomUUID()
  sessionStorage.setItem(key, state)
  location.assign(authorize(el('client').value, redirect, state))
}
el('run').onclick = async () => {
  el('run').disabled = true
  try { await probe(auth, el('folder').value, el('write').checked, report) }
  catch { report('請檢查測試資料夾 ID 或授權') }
  finally { el('run').disabled = false }
}
