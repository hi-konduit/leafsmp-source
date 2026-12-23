// Illegal bot: 1.2 blocks up in one move from the ground. Run with only step = "setback".
const { runCheck, arena, delay } = require('../lib')
const { watchSetbacks, expectSetback, move } = require('./l17-lib')
runCheck('L17-STEP', async bot => {
  await arena(bot)
  await delay(1000)
  bot.physicsEnabled = false
  const setbacks = watchSetbacks(bot)
  const since = Date.now()
  move(bot, 0.5, 202.2, 0.5, false)
  const hit = await expectSetback(setbacks, since, () => true, 'high step was not set back')
  if (hit.y > 201.5) throw new Error('set back to y=' + hit.y)
  console.log('PASS step set back to', hit.x, hit.y, hit.z)
}, { timeoutMs: 90000 })
