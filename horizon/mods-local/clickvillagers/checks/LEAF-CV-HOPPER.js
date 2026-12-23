const { runCheck } = require('../lib')
const { setup, arena, command, waitFor, delay } = require('./cv-lib')
// Click Villagers step 5: hoppers pick villagers up (not babies, not claimed); a head from a hopper
// places the same villager back; a full hopper leaves the villager.
runCheck('LEAF-CV-HOPPER', async bot => {
  const t = setup(bot)
  await arena(bot)
  await command(bot, 'kill @e[type=minecraft:villager]')
  await command(bot, 'clear @s')
  await command(bot, 'gamemode creative @s')
  const failures = []
  const step = async (name, fn) => {
    try { await fn(); console.log(`PASS ${name}`) } catch (e) { failures.push(name); console.log(`FAIL ${name}: ${e.message}`) }
  }
  const chest = async () => {
    const from = t.mark()
    await command(bot, 'data get block 5 200 5 Items')
    await t.expectLine(/Items|data|following/i, from, 'chest data')
    return t.lines.slice(from).join('\n')
  }
  await command(bot, 'setblock 5 201 5 minecraft:hopper[facing=down]')
  await command(bot, 'setblock 5 200 5 minecraft:chest')
  await step('a hopper turns an adult villager into a head in the chest below', async () => {
    await command(bot, 'summon minecraft:villager 5.5 202 5.5 {LeafAnchored:1b,CustomName:\'"Hopper Test"\',VillagerData:{profession:"minecraft:armorer",level:2,type:"minecraft:snow"}}')
    await waitFor(async () => /player_head/.test(await chest()), 12000, 'head in the chest')
    await delay(300)
    if (t.villagers().length !== 0) throw new Error('villager still there')
    const items = await chest()
    if (!/player_head/.test(items) || !/Hopper Test/.test(items)) throw new Error(`chest: ${items.slice(0, 300)}`)
  })
  await step('the head from the hopper puts the same villager back', async () => {
    await command(bot, 'item replace entity @s hotbar.0 from block 5 200 5 container.0')
    await waitFor(() => t.heads().length === 1, 5000, 'head')
    await t.holdSlot(0)
    await t.useOnFloor(-3, 3)
    await waitFor(() => t.villagers().length === 1, 5000, 'villager back')
    const vd = await t.dataGet('@e[type=minecraft:villager,limit=1]', 'VillagerData')
    if (!/snow/.test(vd) || !/armorer/.test(vd)) throw new Error(vd)
  })
  await step('babies are left alone', async () => {
    await command(bot, 'kill @e[type=minecraft:villager]')
    await command(bot, 'summon minecraft:villager 5.5 202 5.5 {LeafAnchored:1b,Age:-24000}')
    await delay(3000)
    if (t.villagers().length !== 1) throw new Error('the baby was taken')
    await command(bot, 'kill @e[type=minecraft:villager]')
    await delay(2500) // the death animation ends
  })
  await step('a claimed villager is left alone', async () => {
    await command(bot, 'give @s minecraft:iron_shovel')
    await waitFor(() => bot.inventory.items().some(i => i.name === 'iron_shovel'), 5000, 'shovel')
    await command(bot, 'gamemode survival @s')
    await command(bot, 'summon minecraft:villager 2.5 201 0.5 {LeafAnchored:1b}')
    const v = await waitFor(() => t.villagers()[0], 5000, 'villager')
    await bot.equip(bot.inventory.items().find(i => i.name === 'iron_shovel'), 'hand')
    await t.interact(v)
    await delay(800)
    const sel = '@e[type=minecraft:villager,limit=1,sort=nearest]'
    await command(bot, 'execute as @e[type=minecraft:villager] run data get entity @s Invulnerable')
    await delay(1500)
    if (!/1b/.test(await t.dataGet(sel, 'Invulnerable'))) throw new Error(`the claim did not happen (test setup): ${t.where()} chat: ${t.lines.slice(-9).join(' | ')}`)
    await command(bot, `tp ${sel} 5.5 202 5.5`)
    await delay(3500)
    if (t.villagers().length !== 1) throw new Error('the claimed villager was taken')
  })
  await step('a full hopper leaves the villager where it is', async () => {
    await command(bot, 'kill @e[type=minecraft:villager]')
    await command(bot, 'fill 5 202 5 5 205 5 minecraft:air')
    for (let i = 0; i < 5; i++) await command(bot, `item replace block 5 201 5 container.${i} with minecraft:stone 64`)
    await command(bot, 'summon minecraft:villager 5.5 202 5.5 {LeafAnchored:1b}')
    await delay(3500)
    if (t.villagers().length !== 1) throw new Error('taken by a full hopper')
  })
  if (failures.length) throw new Error(`failed: ${failures.join('; ')}`)
})
