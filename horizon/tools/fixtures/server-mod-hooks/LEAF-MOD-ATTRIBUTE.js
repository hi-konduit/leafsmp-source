const { runCheck, arena, command, waitFor, delay } = require('../lib')
// Attribute modifiers (fixture command `attr`): a 14-block fall hurts, and with
// the fall-damage modifier set on the player it does not; clearing it brings the hurt back.
runCheck('LEAF-MOD-ATTRIBUTE', async bot => {
  let lines = []
  bot.on('messagestr', s => lines.push(s))
  async function feedback(cmd, text) {
    lines = []
    await command(bot, cmd)
    await waitFor(() => lines.some(s => s.includes(text)), 4000, `${cmd}: ${text} (got: ${lines.join(' | ')})`)
  }
  let lowest = Infinity
  const track = () => { lowest = Math.min(lowest, bot.health) }
  // Full health, then a drop from 215 to the floor; returns the lowest health on the way down.
  async function fallLowest() {
    await command(bot, 'effect give @s instant_health 1 10 true')
    await waitFor(() => bot.health === 20, 4000, 'full health before the fall')
    lowest = bot.health
    bot.on('health', track)
    await command(bot, 'tp @s 0.5 215 0.5')
    await waitFor(() => bot.entity.onGround === false && bot.entity.position.y > 203, 4000, 'airborne')
    await waitFor(() => bot.entity.onGround && bot.entity.position.y < 205, 10000, 'landed')
    await delay(400)
    bot.removeListener('health', track)
    return lowest
  }
  await arena(bot)
  await command(bot, 'gamemode survival @s')
  await delay(300)
  const plain = await fallLowest()
  if (20 - plain < 5) throw new Error(`a plain fall did not hurt: lowest ${plain}`)
  console.log(`PASS a plain 14-block fall hurts (lowest ${plain})`)

  await feedback('attr set', 'attr set ok=true')
  const cancelled = await fallLowest()
  if (20 - cancelled > 0.5) throw new Error(`the modifier did not cancel the fall: lowest ${cancelled}`)
  console.log(`PASS with the modifier set, the same fall does no damage (lowest ${cancelled})`)

  await feedback('attr clear', 'attr clear ok=true')
  const back = await fallLowest()
  if (20 - back < 5) throw new Error(`the fall did not hurt after the modifier was cleared: lowest ${back}`)
  console.log(`PASS clearing the modifier brings the fall damage back (lowest ${back})`)
})
