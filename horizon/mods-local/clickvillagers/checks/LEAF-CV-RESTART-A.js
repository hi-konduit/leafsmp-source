const { runCheck } = require('../lib')
const { setup, arena, command, waitFor, delay } = require('./cv-lib')
const fs = require('fs')
// Click Villagers, part 1 of the restart check: leave a claimed + anchored villager in the world and a
// villager head in the inventory, then the server restarts (LEAF-CV-RESTART-B checks nothing was lost).
runCheck('LEAF-CV-RESTART-A', async bot => {
  const t = setup(bot)
  await arena(bot)
  await command(bot, 'kill @e[type=minecraft:villager]')
  await command(bot, 'clear @s')
  await command(bot, 'gamemode survival @s')
  const same = '@e[type=minecraft:villager,limit=1,sort=nearest]'
  async function uuidOf() {
    const raw = await t.dataGet(same, 'UUID')
    const ints = raw.match(/-?\d+/g).slice(-4).map(Number)
    const hex = ints.map(n => (n >>> 0).toString(16).padStart(8, '0')).join('')
    return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`
  }
  async function give(item) {
    await command(bot, `give ${bot.username} minecraft:${item}`)
    await waitFor(() => bot.inventory.items().some(i => i.name === item), 5000, item)
    await bot.equip(bot.inventory.items().find(i => i.name === item), 'hand')
  }
  const out = {}
  // villager 1: claimed and anchored, stays in the world
  let v = await t.summonLibrarian(2.5, 0.5)
  await give('iron_shovel'); await t.interact(v); await delay(800)
  await give('shears'); await t.interact(v); await delay(800)
  if (!/1b/.test(await t.dataGet(same, 'Invulnerable'))) throw new Error('not claimed')
  if (!/1b/.test(await t.dataGet(same, 'LeafAnchored'))) throw new Error('not anchored')
  out.world = await uuidOf()
  // villager 2: picked up, its head stays in the inventory
  v = await t.summonLibrarian(-2.5, 0.5, ',Tags:["second"]')
  await bot.unequip('hand')
  await command(bot, 'clear @s minecraft:shears')
  await command(bot, 'clear @s minecraft:iron_shovel')
  const v2 = t.villagers().find(e => e.position.x < 0)
  out.head = await t.dataGet('@e[type=minecraft:villager,tag=second,limit=1]', 'UUID')
  const ints = out.head.match(/-?\d+/g).slice(-4).map(Number)
  const hex = ints.map(n => (n >>> 0).toString(16).padStart(8, '0')).join('')
  out.head = `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`
  await t.holdSlot(0)
  await t.interact(v2)
  await waitFor(() => t.heads().length === 1, 5000, 'head in inventory')
  await delay(500)
  if (t.villagers().length !== 1) throw new Error(`${t.villagers().length} villagers in the world`)
  // a second head is left lying in a chest-free spot: dropped as an item entity is covered by PICKUP
  fs.writeFileSync('/tmp/l21-restart.json', JSON.stringify(out))
  console.log('PASS restart part 1 ready', JSON.stringify(out))
  await delay(1500)
})
