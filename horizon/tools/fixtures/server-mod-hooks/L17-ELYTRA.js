// Illegal bot: glides, then moves 6 blocks in one move. Run with only elytra = "setback".
const { runCheck, arena, delay, command, waitFor } = require('../lib')
const { watchSetbacks, expectSetback, move } = require('./l17-lib')
runCheck('L17-ELYTRA', async bot => {
  await arena(bot)
  await command(bot, 'item replace entity @s armor.chest with minecraft:elytra')
  await command(bot, 'tp @s 0.5 220 0.5')
  await delay(500)
  bot.physicsEnabled = false
  // The harness maps numeric entity_action ids down by 2 (mineflayer's old numbering): 6 is START_FALL_FLYING.
  for (let i = 0; i < 6; i++) { move(bot, 0.5, 220 - i * 0.1, 0.5, false); await delay(60) }
  bot._client.write('entity_action', { entityId: bot.entity.id, actionId: 8, jumpBoost: 0 })
  await waitFor(() => bot.entity.elytraFlying, 4000, 'server did not start the glide')
  const setbacks = watchSetbacks(bot)
  const since = Date.now()
  move(bot, 6.5, 219, 0.5, false)
  const hit = await expectSetback(setbacks, since, () => true, 'elytra jump was not set back')
  if (Math.abs(hit.x - 0.5) > 0.5) throw new Error('set back to x=' + hit.x)
  console.log('PASS elytra 6 block move set back to', hit.x, hit.y, hit.z)
}, { timeoutMs: 90000 })
