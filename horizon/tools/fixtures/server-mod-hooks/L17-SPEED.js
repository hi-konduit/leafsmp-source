// Illegal bot: 3 blocks in one move on the ground. Run with only speed = "setback".
const { runCheck, arena, delay } = require('../lib')
const { watchSetbacks, expectSetback, move } = require('./l17-lib')
runCheck('L17-SPEED', async bot => {
  await arena(bot)
  bot.physicsEnabled = false
  const setbacks = watchSetbacks(bot)
  await delay(1500)
  const since = Date.now()
  move(bot, 3.5, 201, 0.5, true)
  const hit = await expectSetback(setbacks, since, () => true, 'speed move was not set back')
  if (Math.abs(hit.x - 0.5) > 0.3) throw new Error('set back to x=' + hit.x + ', not to where the move began')
  console.log('PASS 3 block move set back to', hit.x, hit.y, hit.z)
}, { timeoutMs: 90000 })
