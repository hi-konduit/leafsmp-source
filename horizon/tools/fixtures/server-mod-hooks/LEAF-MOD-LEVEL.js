const fs = require('node:fs')
const path = require('node:path')
const { runCheck, arena, command, waitFor, delay, Vec3 } = require('../lib')
const { layout } = require('../slot')

runCheck('LEAF-MOD-LEVEL', async bot => {
  const messages = () => fs.readFileSync(path.join(layout().dir, 'logs/LEAF-MOD-LEVEL.events.jsonl'), 'utf8')
    .trim().split('\n').filter(Boolean).map(JSON.parse).filter(e => e.type === 'chat').map(e => e.text)
  const failures = []
  async function expect(name, condition) {
    try { await waitFor(condition, 5000, name); console.log(`PASS ${name}`) }
    catch { failures.push(name); console.log(`FAIL ${name}`) }
  }
  const has = text => messages().some(s => s.includes(text))
  // Only the server's replies: the bot's transcript also echoes each command.
  const reply = prefix => messages().filter(s => s.includes('[Server hooks]') && s.includes(prefix)).pop() || ''

  // Weather reaches clients as game_state_change events (start_raining, stop_raining).
  const gameEvents = []
  bot._client.on('game_state_change', p => gameEvents.push(p.reason))

  await arena(bot)
  await command(bot, 'clear @s')

  // Block through the block log: the server answers, and the client sees the change.
  const at = new Vec3(3, 201, 3)
  await command(bot, 'level block set 3 201 3 minecraft:gold_block')
  await expect('set-block accepted', () => has('level block set ok=true'))
  await expect('client sees the placed block', () => bot.blockAt(at)?.name === 'gold_block')
  await command(bot, 'level block get 3 201 3')
  await expect('get-block reads the new state', () => reply('level block get').includes('minecraft:gold_block'))

  // Sky: a block above a column closes it to the sky; removing it reopens it.
  await command(bot, 'level block set 3 240 3 minecraft:stone')
  await command(bot, 'level sky 3 220 3')
  await expect('a block above closes the sky', () => reply('level sky').includes('open=false'))
  await command(bot, 'level block set 3 240 3 minecraft:air')
  await command(bot, 'level sky 3 220 3')
  await expect('removing it reopens the sky', () => reply('level sky').includes('open=true'))

  // Time of day: set, then read back a tick later.
  await command(bot, 'level time set 6000')
  await expect('set-time accepted', () => has('level time set ok=true'))
  await command(bot, 'level time get')
  await expect('get-time reads the new time', () => {
    const m = reply('level time value=').match(/value=(\d+)/)
    return m !== null && Number(m[1]) >= 6000 && Number(m[1]) < 6100
  })

  // Weather: start rain for a while, then stop it.
  await command(bot, 'level weather true false 600')
  await delay(1000)
  console.log('weather events so far:', gameEvents.join(','))
  await expect('rain starts at the client', () => has('level weather ok=true') && gameEvents.includes('start_raining'))
  await command(bot, 'level weather false false 0')
  await expect('rain stops at the client', () => gameEvents.includes('stop_raining'))

  if (failures.length) throw new Error(failures.join('; '))
})
