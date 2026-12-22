const regions = new Map([['1', 'api.pcloud.com'], ['2', 'eapi.pcloud.com']])

export function authorize(clientId, redirect, state) {
  if (!clientId.trim()) throw Error('client ID')
  const url = new URL('https://my.pcloud.com/oauth2/authorize')
  url.search = new URLSearchParams({
    client_id: clientId.trim(), redirect_uri: redirect, response_type: 'token',
    state, force_reapprove: '1'
  })
  return url.href
}

export function callback(fragment, state) {
  const params = new URLSearchParams(fragment.replace(/^#/, ''))
  const one = key => {
    if (params.getAll(key).length !== 1 || !params.get(key)) throw Error('invalid callback')
    return params.get(key)
  }
  if (!state || one('state') !== state) throw Error('state')
  if (params.has('error')) throw Error('denied')
  const host = one('hostname')
  if (regions.get(one('locationid')) !== host || one('token_type').toLowerCase() !== 'bearer')
    throw Error('region or type')
  return {host, token: one('access_token')}
}

// Isolated test account only. Never print credentials, metadata or signed URLs.
export async function probe({host, token}, folder, write, report, request = fetch) {
  if (![...regions.values()].includes(host) || !/^[1-9][0-9]*$/.test(folder)) throw Error('scope')
  const api = async (method, fields, file) => {
    const body = new FormData()
    body.set('auth', token)
    for (const [k, v] of Object.entries(fields)) body.set(k, v)
    if (file) body.set('file', new Blob([file]), crypto.randomUUID() + '.txt')
    try {
      const res = await request('https://' + host + '/' + method, {
        method: 'POST', body, credentials: 'omit', redirect: 'error', referrerPolicy: 'no-referrer'
      })
      if (!res.ok) throw Error()
      const data = await res.json()
      if (data.result !== 0) {
        report(method + ' API error ' + (Number.isInteger(data.result) ? data.result : '?'))
        return
      }
      report(method + ' OK')
      return data
    } catch {
      report(method + ' failed (network, CORS, HTTP or JSON)')
    }
  }
  const start = await api('diff', {last: '0'})
  const list = await api('listfolder', {folderid: folder})
  if (!write || list?.metadata?.contents?.length !== 0 || !Number.isSafeInteger(start?.diffid)) return
  const fixture = 'AZSync test ' + crypto.randomUUID()
  const uploaded = await api('uploadfile', {folderid: folder, nopartial: '1', renameifexists: '1'}, fixture)
  const id = uploaded?.metadata?.[0]?.fileid
  if (!Number.isSafeInteger(id)) return
  const diff = await api('diff', {diffid: String(start.diffid)})
  report(diff?.entries?.some(e => e.metadata?.fileid === id) ? 'event seen' : 'event unconfirmed')
  const link = await api('getfilelink', {fileid: String(id)})
  if (!link) return
  const cdn = link.hosts?.[0]
  if (!/^[a-z0-9.-]+\.pcloud\.com$/i.test(cdn) || !link.path?.startsWith('/')) {
    report('unverified download host or path')
    return
  }
  try {
    const res = await request('https://' + cdn + link.path, {credentials:'omit', redirect:'error', referrerPolicy:'no-referrer'})
    report(res.ok && await res.text() === fixture ? 'download verified' : 'download mismatch')
  } catch { report('download failed') }
}
