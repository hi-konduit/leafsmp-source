// Isolated illegal-packet smoke test; server logs supply the detector verdict.
const { runCheck, arena, delay, command } = require('../lib')
runCheck('L17-MOVEMENT', async bot => {
  await arena(bot)
  await command(bot, 'gamemode survival @s')
  await delay(1000)
  bot.physicsEnabled = false
  const { x, y, z } = bot.entity.position
  for (let i = 0; i < 65; i++) {
    bot._client.write('tick_end', {})
    await delay(3)
  }
  await delay(1000)
  bot._client.write('position', { x: x + 25, y, z, flags: { onGround: false, hasHorizontalCollision: false } })
  await delay(2000)
  console.log('PASS sent accelerated tick ends and a long movement packet')
}, { timeoutMs: 90000 })
