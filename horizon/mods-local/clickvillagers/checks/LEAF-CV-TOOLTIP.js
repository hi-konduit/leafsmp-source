const { runCheck } = require('../lib')
const { setup, arena, command, waitFor, delay } = require('./cv-lib')
// Click Villagers step 3: the head's description shows the important trades (a librarian: only books),
// the owner, the trading status and the anchor status.
runCheck('LEAF-CV-TOOLTIP', async bot => {
  const t = setup(bot)
  await arena(bot)
  await command(bot, 'kill @e[type=minecraft:villager]')
  await command(bot, 'clear @s')
  await command(bot, 'gamemode survival @s')
  const failures = []
  const step = async (name, fn) => {
    try { await fn(); console.log(`PASS ${name}`) } catch (e) { failures.push(name); console.log(`FAIL ${name}: ${e.message}`) }
  }
  async function headText() {
    const from = t.mark()
    await command(bot, 'data get entity @s Inventory[{id:"minecraft:player_head"}].components."minecraft:lore"')
    return t.expectLine(/lore|following|data/i, from, 'lore data').then(() => t.lines.slice(from).join('\n'))
  }
  await step('a librarian head lists its books, not the paper trade', async () => {
    const v = await t.summonLibrarian()
    await t.holdSlot(0)
    await t.interact(v)
    await waitFor(() => t.heads().length === 1, 5000, 'head')
    const text = await headText()
    if (!/Mending/.test(text)) throw new Error(`no Mending line: ${text.slice(0, 400)}`)
    if (/Paper/.test(text)) throw new Error('the paper trade is shown')
    if (!/Librarian/.test(text) || !/Journeyman/.test(text)) throw new Error('profession or level missing')
    if (!/Not claimed/.test(text) || !/Anchored: no/.test(text)) throw new Error('claim or anchor status missing')
    if (!/5 Emerald/.test(text)) throw new Error('book price missing')
  })
  await step('an anchored, claimed villager shows owner, trading and anchor status', async () => {
    await command(bot, 'clear @s')
    await command(bot, 'kill @e[type=minecraft:villager]')
    await delay(300)
    const v = await t.summonLibrarian(2.5, 0.5, ',LeafAnchored:1b')
    await command(bot, 'give @s minecraft:iron_shovel')
    await waitFor(() => bot.inventory.items().some(i => i.name === 'iron_shovel'), 5000, 'shovel')
    await bot.equip(bot.inventory.items().find(i => i.name === 'iron_shovel'), 'hand')
    await t.interact(v)
    await delay(800)
    // The owner shift-clicks with an empty hand: the menu opens; pick up from the menu command.
    await bot.unequip('hand')
    const uuid = (await t.dataGet('@e[type=minecraft:villager,limit=1]', 'UUID'))
    const ints = uuid.match(/-?\d+/g).slice(-4).map(Number)
    const hex = ints.map(n => (n >>> 0).toString(16).padStart(8, '0')).join('')
    const id = `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`
    await command(bot, `cv pickup ${id}`)
    await waitFor(() => t.heads().length === 1, 5000, 'head from the menu command')
    const text = await headText()
    if (!/Owner: HarnessBot/.test(text)) throw new Error(`owner missing: ${text.slice(0, 500)}`)
    if (!/Trading: open to everyone/.test(text)) throw new Error('trading status missing')
    if (!/Anchored: stays where it is/.test(text)) throw new Error('anchor status missing')
  })
  if (failures.length) throw new Error(`failed: ${failures.join('; ')}`)
})
