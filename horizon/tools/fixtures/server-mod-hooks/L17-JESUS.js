// Illegal bot: stands on top of open water for 7 s. Run with only jesus = "setback". The setback lets it into the water.
const { runCheck, arena, delay, command } = require('../lib')
const { watchSetbacks, expectSetback, move } = require('./l17-lib')
runCheck('L17-JESUS', async bot => {
  await arena(bot)
  await command(bot, 'fill 2 199 2 6 199 6 minecraft:stone')
  await command(bot, 'fill 2 200 2 6 200 6 minecraft:water')
  await delay(1000)
  // The bot's own physics would keep reporting where it fell to.
  bot.physicsEnabled = false
  await command(bot, 'tp @s 4.5 201.0 4.5')
  await delay(800)
  const setbacks = watchSetbacks(bot)
  const since = Date.now()
  for (let i = 0; i < 160 && !setbacks.some(e => e.at >= since); i++) { move(bot, 4.5, 201.0, 4.5, true); await delay(60) }
  const hit = await expectSetback(setbacks, since, e => e.y < 200.5, 'water walking was not set back into the water')
  console.log('PASS water walking set back to', hit.x, hit.y, hit.z)
}, { timeoutMs: 90000 })
