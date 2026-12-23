// Run only with [anticheat] no_fall = "setback" on the disposable slot.
const { runCheck, arena, delay, command, waitFor } = require('../lib')
runCheck('L17-NOFALL-DAMAGE', async bot => {
  await arena(bot)
  await command(bot, 'gamemode survival @s')
  await command(bot, 'effect clear @s')
  bot.physicsEnabled = false
  await command(bot, 'tp @s 0.5 210 0.5')
  await delay(300)
  const initial = bot.health
  for (let i = 1; i <= 18; i++) {
    bot._client.write('position', { x: 0.5, y: 210 - i * 0.5, z: 0.5, flags: { onGround: true, hasHorizontalCollision: false } })
    await delay(100)
  }
  await waitFor(() => bot.health < initial, 5000, 'server did not apply fall damage')
  console.log(`PASS server fall damage despite false ground claims: ${initial} -> ${bot.health}`)
}, { timeoutMs: 90000 })
