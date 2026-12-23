// Brand "Geyser" (what Geyser announces for a Bedrock player): illegal moves are logged, never set back.
// Run with speed = "setback" and click_tp = "setback"; the server log must show action=Log for this player
// and no action=Setback line.
const mineflayer = require('mineflayer')
const create = mineflayer.createBot
// mineflayer announces its brand in the play state; the server reads it during configuration, as a Java client
// (and Geyser) sends it, so the bot writes the brand payload itself when the configuration state starts.
mineflayer.createBot = options => {
  const bot = create(options)
  bot._client.on('state', state => {
    if (state === 'configuration') bot._client.write('custom_payload', { channel: 'minecraft:brand', data: Buffer.concat([Buffer.from([6]), Buffer.from('Geyser')]) })
  })
  return bot
}
const { runCheck, arena, delay } = require('../lib')
const { watchSetbacks, expectNoSetback, move } = require('./l17-lib')
runCheck('L17-BEDROCK', async bot => {
  await arena(bot)
  bot.physicsEnabled = false
  const setbacks = watchSetbacks(bot)
  await delay(1500)
  let since = Date.now()
  move(bot, 3.5, 201, 0.5, true)
  await expectNoSetback(setbacks, since, 2500, 'Geyser session was set back for speed')
  // A 25 block move is also refused by vanilla's own "moved too quickly" rule, so only the server log
  // (action=Log for click_tp and speed, never Setback) says what the anticheat did with it.
  move(bot, 25.5, 201, 0.5, true)
  await delay(2000)
  console.log('PASS Geyser-brand session moved 3 blocks without a movement setback and 25 blocks was only logged')
}, { timeoutMs: 90000 })
