const { runCheck, command, delay, assertConnected, waitFor } = require('../lib')
const mineflayer = require('mineflayer')
const { layout } = require('../slot')
runCheck('BOT-MOVEMENT-TICK-END', async bot => {
  // lib.connect emits tick_end after position/position_look, as vanilla requires.
  await command(bot, 'gamemode creative @s')
  for (const collision of [false, true]) {
    const { x, y, z } = bot.entity.position
    bot._client.write('position', { x, y, z, flags: { onGround: false, hasHorizontalCollision: collision } })
    await delay(250)
    assertConnected(bot)
  }
  await delay(2000); assertConnected(bot)
  console.log('PASS translated finite positions and both collision flag values with tick_end')
  let plain, reason
  try {
    plain = mineflayer.createBot({ host: '127.0.0.1', port: layout().proxyPort,
      username: 'PlainMoveBot', auth: 'offline', version: '1.21.11', hideErrors: true })
    plain.on('error', () => {})
    plain.on('kicked', value => { reason = JSON.stringify(value) })
    // Force the missing-tick_end case deterministically after spawn.
    plain.once('spawn', () => {
      plain.physicsEnabled = false
      const { x, y, z } = plain.entity.position
      for (let i = 0; i < 2; i++) plain._client.write('position', {
        x, y, z, flags: { onGround: false, hasHorizontalCollision: false }
      })
    })
    await waitFor(() => reason, 30000, 'plain bot was not kicked')
    if (!reason.includes('invalid_player_movement') && !reason.includes('Invalid move player')) throw new Error(reason)
    console.log(`PASS missing tick_end rejected like vanilla: ${reason}`)
  } finally { plain?.end() }
})
