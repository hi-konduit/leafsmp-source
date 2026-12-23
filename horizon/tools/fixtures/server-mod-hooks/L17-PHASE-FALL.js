// Exercises the swept-collision and unsupported-ground diagnostics in slot 12.
const { runCheck, arena, delay, command } = require('../lib')
runCheck('L17-PHASE-FALL', async bot => {
  await arena(bot)
  await command(bot, 'fill 2 201 -1 2 203 1 minecraft:stone')
  await command(bot, 'gamemode survival @s')
  await command(bot, 'tp @s 0.5 201 0.5')
  await delay(800)
  bot.physicsEnabled = false
  bot._client.write('position', { x: 3.5, y: 201, z: 0.5, flags: { onGround: true, hasHorizontalCollision: false } })
  await delay(1000)
  await command(bot, 'tp @s 0.5 209 0.5')
  await delay(1000)
  for (let i = 1; i <= 10; i++) {
    bot._client.write('position', { x: 0.5, y: 209 - i * 0.5, z: 0.5, flags: { onGround: true, hasHorizontalCollision: false } })
    await delay(100)
  }
  await delay(1000)
  console.log('PASS sent wall crossing and repeated unsupported ground claims')
}, { timeoutMs: 90000 })
