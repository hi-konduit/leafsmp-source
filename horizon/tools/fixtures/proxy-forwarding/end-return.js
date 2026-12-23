const home = process.env.HOME
const assert = require('node:assert/strict')
const { runCheck, command, waitFor } = require(home + '/horizon-eval/harness/agent-harness/e2e/bot/lib')
runCheck('END-POLICY-RETURN', async bot => {
  assert.match(String(bot.game.dimension), /the_end/, 'control must have saved the player in the End')
  await command(bot, 'gamemode creative @s')
  await command(bot, 'tp @s 103.5 49 0.5')
  await command(bot, 'setblock 100 49 0 minecraft:end_portal')
  await command(bot, 'tp @s 100.5 49 0.5')
  await waitFor(() => /overworld/.test(String(bot.game.dimension)), 15000, 'disabled End entry must still allow exiting the End')
  console.log('PASS allow_end=false: saved End player can leave through End portal')
})
