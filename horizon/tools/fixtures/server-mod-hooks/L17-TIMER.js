// Illegal bot: more client ticks than wall time (Timer / Blink catch-up). Run with only timer = "setback".
const { runCheck, arena, delay, command } = require('../lib')
const { watchSetbacks, expectSetback } = require('./l17-lib')
runCheck('L17-TIMER', async bot => {
  await arena(bot)
  bot.physicsEnabled = false
  const setbacks = watchSetbacks(bot)
  await delay(1500)
  const since = Date.now()
  for (let i = 0; i < 90; i++) { bot._client.write('tick_end', {}); await delay(2) }
  await expectSetback(setbacks, since, () => true, 'timer burst was not set back')
  console.log('PASS timer burst (90 client ticks in under 1 s) was set back by the server')
}, { timeoutMs: 90000 })
