// Illegal bot: a 25 block teleport in one move. Run with only click_tp = "setback".
const { runCheck, arena, delay } = require('../lib')
const { watchSetbacks, expectSetback, move } = require('./l17-lib')
runCheck('L17-CLICK-TP', async bot => {
  await arena(bot)
  bot.physicsEnabled = false
  const setbacks = watchSetbacks(bot)
  await delay(1500)
  const since = Date.now()
  move(bot, 25.5, 201, 0.5, true)
  const hit = await expectSetback(setbacks, since, () => true, 'click tp was not set back')
  if (Math.abs(hit.x - 0.5) > 0.3) throw new Error('set back to x=' + hit.x)
  console.log('PASS 25 block move set back to', hit.x, hit.y, hit.z)
}, { timeoutMs: 90000 })
