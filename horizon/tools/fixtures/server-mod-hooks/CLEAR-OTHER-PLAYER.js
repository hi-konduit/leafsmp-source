const { runCheck, command, waitFor, delay, assertConnected } = require('../lib')
const { platform, assert, makeSections } = require('../tier2')
const { joinSecond } = require('./combat-lib')

// L9: `/clear <player>` run by an operator clears that player's inventory (Inventory.clearOrCountMatchingItems
// on the target), not the operator's own. Before the fix the operator's stone went and the target kept it.
const count = (bot, name) => bot.inventory.items()
  .filter(i => i.name === name)
  .reduce((sum, i) => sum + i.count, 0)

runCheck('CLEAR-OTHER-PLAYER', async bot => {
  await platform(bot)
  const { section, finish } = makeSections(bot)
  const other = await joinSecond(bot, 'L9Target')
  try {
    await command(bot, 'clear @s')
    await command(bot, 'clear L9Target')
    await command(bot, 'give @s minecraft:stone 5')
    await command(bot, 'give L9Target minecraft:diamond 3')
    await waitFor(() => count(bot, 'stone') === 5, 5000, 'operator did not receive the stone')
    await waitFor(() => other.inventory.items().some(i => i.name === 'diamond'), 5000, 'target did not receive the diamonds')

    await section('clear-of-another-player-clears-the-target', async () => {
      await command(bot, 'clear L9Target')
      await waitFor(() => other.inventory.items().every(i => i.name !== 'diamond'), 5000, 'target still holds diamonds')
      await delay(300)
      const self = count(bot, 'stone')
      const target = other.inventory.items().filter(i => i.name === 'diamond').reduce((sum, i) => sum + i.count, 0)
      bot.harnessEvent('clearOther', { self, target })
      assert(self === 5, `the operator's own stone must be untouched: ${self}`)
      assert(target === 0, `the target's diamonds must be cleared: ${target}`)
    })

    await section('clear-of-self-still-clears-self', async () => {
      await command(bot, 'clear @s minecraft:stone')
      await waitFor(() => count(bot, 'stone') === 0, 5000, 'operator still holds stone after clearing self')
    })
  } finally { other.end() }
  assertConnected(bot)
  finish()
}, { timeoutMs: 90000 })
