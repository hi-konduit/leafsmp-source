// Illegal bot: sinks 2.5 blocks straight down through the floor in one move. Run with only phase = "setback".
// Vanilla's own refusal only looks at horizontal difference, so this move is only caught by the phase check.
const { runCheck, arena, delay } = require('../lib')
const { watchSetbacks, expectSetback, move } = require('./l17-lib')
runCheck('L17-PHASE', async bot => {
  await arena(bot)
  await delay(1000)
  bot.physicsEnabled = false
  const setbacks = watchSetbacks(bot)
  const since = Date.now()
  move(bot, 0.5, 198.5, 0.5, false)
  const hit = await expectSetback(setbacks, since, () => true, 'move through the floor was not set back')
  if (hit.y < 200.5) throw new Error('set back to y=' + hit.y)
  console.log('PASS move through the floor set back to', hit.x, hit.y, hit.z)
}, { timeoutMs: 90000 })
