// Exercises stationary airborne and repeated rising packet sequences.
const { runCheck, arena, delay, command } = require('../lib')
runCheck('L17-HOVER-CLIMB', async bot => {
  await arena(bot)
  await command(bot, 'gamemode survival @s')
  bot.physicsEnabled = false
  await command(bot, 'tp @s 0.5 210 0.5')
  await delay(300)
  const write = (y, onGround = false) => bot._client.write('position', {
    x: 0.5, y, z: 0.5, flags: { onGround, hasHorizontalCollision: false }
  })
  for (let i = 0; i < 115; i++) { write(210); await delay(60) }
  for (let i = 1; i <= 15; i++) { write(210 + i * 0.2); await delay(60) }
  write(213, true); await delay(100)
  write(214.2, false); await delay(1000)
  console.log('PASS sent sustained hover, climb and step movement')
}, { timeoutMs: 90000 })
