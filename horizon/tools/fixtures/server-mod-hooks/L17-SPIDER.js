// Illegal bot: climbs 6 blocks of air at 0.15 per move, a move every 25 ms (the server body falls a little between moves,
// so a slow client leaves gaps that no real cheat client leaves). Run with only spider = "setback". The setback goes to the floor.
const { runCheck, arena, delay } = require('../lib')
const { watchSetbacks, expectSetback, move } = require('./l17-lib')
runCheck('L17-SPIDER', async bot => {
  await arena(bot)
  await delay(1000)
  bot.physicsEnabled = false
  const setbacks = watchSetbacks(bot)
  const since = Date.now()
  for (let i = 1; i <= 40 && !setbacks.some(e => e.at >= since); i++) { move(bot, 0.5, 201 + i * 0.15, 0.5, false); await delay(25) }
  const hit = await expectSetback(setbacks, since, e => e.y < 201.5, 'climb was not set back to the floor')
  console.log('PASS climb set back to', hit.x, hit.y, hit.z)
}, { timeoutMs: 90000 })
