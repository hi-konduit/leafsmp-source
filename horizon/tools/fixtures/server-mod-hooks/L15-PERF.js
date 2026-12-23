const { connect, runCheck, command, waitFor, delay } = require('../lib')
const fs = require('node:fs')
const path = require('node:path')
const { layout } = require('../slot')

runCheck('L15-PERF', async bot => {
  const messages = []
  bot.on('messagestr', text => messages.push(text))
  await command(bot, 'gamemode creative @s')
  await command(bot, 'time set midnight')
  await command(bot, 'gamerule spawn_mobs false')
  await command(bot, 'tp @s 1040 210 1040')
  await delay(2000)
  await command(bot, 'fill 1030 200 1030 1050 200 1050 minecraft:stone')
  await command(bot, 'kill @e[tag=l15perf]')
  await command(bot, 'scoreboard objectives add l15perf dummy')
  for (let i = 0; i < 200; i++) {
    const x = 1031.5 + (i % 20)
    const z = 1031.5 + Math.floor(i / 20)
    await command(bot, `summon minecraft:zombie ${x} 201 ${z} {NoAI:1b,NoGravity:1b,PersistenceRequired:1b,Tags:["l15perf"]}`)
  }
  await command(bot, 'execute store result score @s l15perf if entity @e[tag=l15perf,type=minecraft:zombie]')
  await command(bot, 'scoreboard players get @s l15perf')
  await waitFor(() => messages.some(m => /\b200\b/.test(m) && /l15perf/.test(m)), 8000, 'server did not confirm 200 tagged zombies')
  console.log('PASS server confirms 200 tagged zombies')
  const bots = []
  let chunks = 0
  const log = path.join(layout().dir, 'logs', 'latest.log')
  console.log(`PERF_JOIN_START ${Date.now()} offset=${fs.statSync(log).size}`)
  try {
    for (let i = 0; i < 19; i++) {
      const b = await connect(b => b._client.on('map_chunk', () => { chunks++ }), `L15Perf${i}`)
      bots.push(b)
      await command(bot, `tp L15Perf${i} ${1036 + (i % 4)} 201 ${1044 + Math.floor(i / 4)}`)
    }
    if (bots.length !== 19 || bots.some(b => b.harnessFailure || !b.entity)) throw Error('not all 20 bots are connected')
    console.log('PASS 20 bots connected with 200 tagged zombies')
    console.log(`PERF_STEADY_START ${Date.now()} offset=${fs.statSync(log).size} chunks=${chunks}`)
    await delay(20000)
    if (bots.some(b => b.harnessFailure || !b.entity)) throw Error('bot disconnected during steady measurement')
    console.log(`PERF_STEADY_END ${Date.now()} offset=${fs.statSync(log).size} chunks=${chunks}`)
  } finally {
    for (const b of bots) b.end()
    await command(bot, 'gamerule spawn_mobs true')
  }
}, { timeoutMs: 300000 })
