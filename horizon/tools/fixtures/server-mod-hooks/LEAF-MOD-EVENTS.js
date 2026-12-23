const fs = require('node:fs')
const path = require('node:path')
const { runCheck, connect, arena, command, waitFor, delay } = require('../lib')
const { layout } = require('../slot')
runCheck('LEAF-MOD-EVENTS', async bot => {
  const messages = () => fs.readFileSync(path.join(layout().dir, 'logs/LEAF-MOD-EVENTS.events.jsonl'), 'utf8')
    .trim().split('\n').filter(Boolean).map(JSON.parse).filter(e => e.type === 'chat').map(e => e.text)
  const failures = []
  async function expect(name, condition) {
    try { await waitFor(condition, 3000, name); console.log(`PASS ${name}`) }
    catch { failures.push(name); console.log(`FAIL ${name}`) }
  }
  const has = text => messages().some(s => s.includes(text))
  const swap = () => bot._client.write('block_dig', { status: 6, location: { x: 0, y: 0, z: 0 }, face: 0, sequence: 0 })
  await arena(bot)
  await command(bot, 'clear @s')
  if (bot.inventory.slots[45]) {
    // Vanilla `clear` leaves the offhand alone here; `inv take` empties it.
    await command(bot, 'inv take offhand 64')
    await waitFor(() => !bot.inventory.slots[45], 5000, 'clear offhand')
  }
  await command(bot, 'give @s minecraft:stick')
  await waitFor(() => bot.inventory.items().some(i => i.name === 'stick'), 5000, 'stick setup')
  await bot.equip(bot.inventory.items().find(i => i.name === 'stick'), 'hand')
  await command(bot, 'hooks allow')
  swap()
  await waitFor(() => bot.inventory.slots[45]?.name === 'stick', 5000, 'vanilla swap did not occur')
  await expect('swap event permits vanilla offhand update', () => has('swap HarnessBot veto=false'))
  await command(bot, 'hooks cancel')
  swap()
  await delay(500)
  await expect('swap veto preserves offhand and main hand', () => has('swap HarnessBot veto=true') &&
    bot.inventory.slots[45]?.name === 'stick' && !bot.heldItem)
  await command(bot, 'hooks allow')
  bot.setControlState('sneak', true)
  await delay(250)
  bot.setControlState('sneak', false)
  await expect('sneak press event', () => has('sneak HarnessBot true'))
  await expect('sneak release event', () => has('sneak HarnessBot false'))
  await command(bot, 'give @s minecraft:golden_apple[minecraft:custom_data={leaf_event:1b}] 1')
  await waitFor(() => bot.inventory.items().some(i => i.name === 'golden_apple'), 5000, 'food setup')
  await bot.equip(bot.inventory.items().find(i => i.name === 'golden_apple'), 'hand')
  bot.activateItem()
  await delay(2200)
  bot.deactivateItem()
  await expect('consumed item includes custom_data', () => messages().some(s => s.includes('consumed HarnessBot ') && s.includes('minecraft:golden_apple') && s.includes('leaf_event:1b')))
  await command(bot, 'gamerule keepInventory true')
  await command(bot, 'gamemode survival @s')
  let spawns = 0
  bot.on('spawn', () => spawns++)
  await command(bot, 'kill @s')
  await waitFor(() => spawns > 0 && bot.health > 0, 15000, 'vanilla respawn after kill')
  await expect('death without killer', () => has('died HarnessBot killer=none'))
  await expect('respawn with new living body', () => has('respawned HarnessBot health=20'))
  await arena(bot)
  let other
  try {
    other = await connect(() => {}, 'LeafKiller')
    await command(bot, 'tp LeafKiller 0 201 2')
    await command(bot, 'gamemode creative LeafKiller')
    await command(bot, 'effect give LeafKiller minecraft:strength 30 20 true')
    await command(bot, 'gamemode survival @s')
    const prior = spawns
    await waitFor(() => Object.values(other.entities).some(e => e.username === 'HarnessBot'), 5000, 'victim visible')
    other.attack(Object.values(other.entities).find(e => e.username === 'HarnessBot'))
    await waitFor(() => spawns > prior && bot.health > 0, 15000, 'vanilla respawn after player attack')
    await expect('player death includes killer identity and UUID', () => messages().some(s => /died HarnessBot killer=LeafKiller minecraft:player [0-9a-f-]{36}/.test(s)))
    await expect('one death event per life', () => messages().filter(s => s.includes('died HarnessBot killer=')).length === 2)
  } finally { other?.quit() }
  await command(bot, 'gamemode creative @s')
  if (failures.length) throw new Error(failures.join('; '))
})
