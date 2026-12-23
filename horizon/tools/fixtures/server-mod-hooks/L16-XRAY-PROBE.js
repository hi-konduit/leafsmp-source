const { connect, runCheck, command, waitFor, delay, Vec3 } = require('../lib')

// Diagnostic for the L14-ANTI-XRAY slot-dependent failure: what a joining observer holds at (40,183,40)
// over time, and after the chunk is sent a second time.
runCheck('L16-XRAY-PROBE', async bot => {
  const ore = new Vec3(40, 183, 40)
  bot.on('messagestr', t => console.log(`PROBE chat: ${t}`))
  const wait = Number(process.env.PROBE_DELAY || 500)
  await command(bot, 'gamemode creative @s')
  await command(bot, 'fill 37 180 37 43 186 43 stone')
  await command(bot, 'fill 42 183 40 43 184 40 air')
  await command(bot, 'setblock 40 183 40 minecraft:diamond_ore')
  await delay(wait)
  console.log(`PROBE bot row=${[37, 38, 39, 40, 41, 42, 43].map(x => (bot.blockAt(new Vec3(x, 183, 40))?.name || '?').slice(0, 4)).join(',')}`)
  const row = o => [37, 38, 39, 40, 41, 42, 43].map(x => (o.blockAt(new Vec3(x, 183, 40))?.name || '?').slice(0, 4)).join(',')
  const t0 = Date.now()
  const observer = await connect(() => {}, 'L14Observer')
  try {
    await waitFor(() => observer.blockAt(ore) !== null, 8000, 'chunk')
    console.log(`PROBE first +${Date.now() - t0}ms ore=${observer.blockAt(ore)?.name} row=${row(observer)} server=${bot.blockAt(ore)?.name}`)
    let last = ''
    for (let i = 0; i < 24; i++) {
      await delay(250)
      const s = `ore=${observer.blockAt(ore)?.name} row=${row(observer)}`
      if (s !== last) console.log(`PROBE +${Date.now() - t0}ms ${s}`)
      last = s
    }
    await command(bot, 'tp L14Observer 40.5 195 440.5')
    await delay(3000)
    await command(bot, 'tp L14Observer 40.5 195 40.5')
    await delay(4000)
    console.log(`PROBE resent ore=${observer.blockAt(ore)?.name} row=${row(observer)}`)
  } finally {
    observer.end()
  }
})
