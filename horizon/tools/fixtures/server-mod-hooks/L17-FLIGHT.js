// Illegal bot: hovers 9 blocks up for 7 s. Run with only flight = "setback". The setback goes down to the floor.
const { runCheck, arena, delay, command } = require('../lib')
const { watchSetbacks, expectSetback, move } = require('./l17-lib')
runCheck('L17-FLIGHT', async bot => {
  await arena(bot)
  await delay(1000)
  // The bot's own physics would keep reporting where it fell to.
  bot.physicsEnabled = false
  await command(bot, 'tp @s 0.5 210 0.5')
  await delay(500)
  const setbacks = watchSetbacks(bot)
  const since = Date.now()
  for (let i = 0; i < 130 && !setbacks.some(e => e.at >= since); i++) { move(bot, 0.5, 210, 0.5, false); await delay(60) }
  const hit = await expectSetback(setbacks, since, e => e.y < 205, 'hover was not set back down to the floor')
  console.log('PASS hover set back to', hit.x, hit.y, hit.z)
}, { timeoutMs: 90000 })
