// LEAF-DISCORD-BRIDGE: the Discord bridge API against a real server. Needs leaf-bridge.json and the secret in the
// slot directory (m4_checks.py bridge writes them, with code_ttl_seconds = 4).
const fs = require('node:fs')
const path = require('node:path')
const { runCheck, connect, waitFor, delay } = require('../lib')
const { layout } = require('../slot')
runCheck('LEAF-DISCORD-BRIDGE', async bot => {
  const dir = layout().dir
  const cfg = JSON.parse(fs.readFileSync(path.join(dir, 'leaf-bridge.json'), 'utf8'))
  const secret = fs.readFileSync(path.join(dir, cfg.secret_file), 'utf8').trim()
  const base = `http://127.0.0.1:${cfg.bind.split(':').pop()}`
  const api = async (method, url, body) => {
    const r = await fetch(base + url, { method, headers: { Authorization: `Bearer ${secret}`, 'Content-Type': 'application/json' },
      body: body ? JSON.stringify(body) : undefined })
    return { status: r.status, body: await r.json() }
  }
  const failures = []
  const expect = (name, ok, detail = '') => {
    console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${ok ? '' : ' ' + JSON.stringify(detail)}`)
    if (!ok) failures.push(name)
  }
  const lines = []
  bot.on('messagestr', s => lines.push(s))
  const sawLine = (re, ms = 5000) => waitFor(() => lines.some(l => re.test(l)), ms, `line ${re}`).then(() => true, () => false)

  // Auth: no secret, wrong secret.
  const bad = await fetch(base + '/v1/status', { headers: { Authorization: 'Bearer nope' } })
  expect('wrong secret is refused (401)', bad.status === 401)
  expect('no secret is refused (401)', (await fetch(base + '/v1/status')).status === 401)

  // Status lists the player.
  await waitFor(async () => (await api('GET', '/v1/status')).body.players.some(p => p.name === 'HarnessBot'), 8000, 'status lists HarnessBot').catch(() => {})
  const st = await api('GET', '/v1/status')
  expect('status lists the online player', st.body.players.some(p => p.name === 'HarnessBot'), st.body)

  // Event stream: take the cursor, then chat events arrive.
  const first = await api('GET', '/v1/events')
  let { boot, next } = first.body
  const poll = async pred => {
    const deadline = Date.now() + 8000
    while (Date.now() < deadline) {
      const r = (await api('GET', `/v1/events?boot=${boot}&after=${next}&wait=2`)).body
      next = r.next
      const hit = r.events.find(pred)
      if (hit) return hit
    }
    return null
  }
  bot.chat('hello class assassin')
  const plain = await poll(e => e.t === 'chat' && e.name === 'HarnessBot')
  expect('chat event reaches the API', plain && plain.text === 'hello class assassin', plain)
  bot.chat('what the fuck assassin')
  const bad1 = await poll(e => e.t === 'chat' && e.name === 'HarnessBot')
  expect('filter masks a word in game chat events', bad1 && bad1.text === 'what the *** assassin', bad1)
  expect('players see the masked chat', await sawLine(/<HarnessBot> what the \*\*\* assassin/))
  expect('players never see the raw word', !lines.some(l => /fuck/.test(l)), lines)
  expect('class and assassin are not masked', plain && !plain.text.includes('***'))

  // Join and leave events.
  let guest
  const joined = poll(e => e.t === 'join' && e.name === 'LeafGuest')
  guest = await connect(() => {}, 'LeafGuest')
  expect('join event', !!(await joined))
  const left = poll(e => e.t === 'leave' && e.name === 'LeafGuest')
  guest.end()
  expect('leave event', !!(await left))

  // Discord -> game.
  const say = await api('POST', '/v1/say', { discord_id: '111', name: 'Tester', text: 'hi class assassin fuck', deny_blocked: true })
  expect('say is delivered', say.status === 200 && say.body.delivered === true, say.body)
  expect('Discord message shows in game, masked', await sawLine(/\[Discord\] Tester: hi class assassin \*\*\*$/), lines.slice(-5))
  const blocked = await api('POST', '/v1/say', { discord_id: '111', name: 'Tester', text: 'you nigger', deny_blocked: true })
  expect('block-list word is not delivered', blocked.body.delivered === false && blocked.body.blocked.length > 0, blocked.body)

  // Linking: code from /link, one use, then expiry.
  let code
  bot.chat('/link')
  expect('/link gives a code', await sawLine(/link code is [A-Z2-9]{6}/))
  code = lines.map(l => /link code is ([A-Z2-9]{6})/.exec(l)).filter(Boolean).pop()?.[1]
  const wrong = await api('POST', '/v1/link', { code: 'AAAAAA', discord_id: '777' })
  expect('wrong code is refused', wrong.status === 404, wrong.body)
  const ok = await api('POST', '/v1/link', { code, discord_id: '777' })
  expect('code links the account', ok.status === 200 && ok.body.name === 'HarnessBot', ok.body)
  const again = await api('POST', '/v1/link', { code, discord_id: '778' })
  expect('code works only once', again.status === 404, again.body)
  const links = await api('GET', '/v1/links')
  expect('mapping is stored', links.body.links['777']?.name === 'HarnessBot' && !links.body.links['778'], links.body)
  const linkedSay = await api('POST', '/v1/say', { discord_id: '777', name: 'DiscordName', text: 'linked hello' })
  expect('linked player is shown by Minecraft name', linkedSay.body.name === 'HarnessBot' && await sawLine(/\[Discord\] HarnessBot: linked hello/), linkedSay.body)
  const evChat = await poll(e => e.t === 'linked')
  expect('linked event', !!evChat)
  bot.chat('/unlink')
  expect('/unlink in game', await sawLine(/Unlinked from Discord/))
  expect('mapping removed', Object.keys((await api('GET', '/v1/links')).body.links).length === 0)
  bot.chat('/link')
  const lenBefore = lines.length
  expect('second code', await sawLine(/link code is [A-Z2-9]{6}/))
  const code2 = lines.slice(lenBefore - 1).map(l => /link code is ([A-Z2-9]{6})/.exec(l)).filter(Boolean).pop()?.[1]
  await delay((cfg.code_ttl_seconds || 4) * 1000 + 1500)
  const late = await api('POST', '/v1/link', { code: code2, discord_id: '779' })
  expect('expired code is refused', late.status === 410 || late.status === 404, late.body)

  // Filter API.
  const f = await api('POST', '/v1/filter', { text: 'f.u.c.k class Scunthorpe' })
  expect('filter API normalises', f.body.text === '*** class Scunthorpe', f.body)
  if (failures.length) throw new Error(`failed: ${failures.join('; ')}`)
}, { timeoutMs: 120000 })
