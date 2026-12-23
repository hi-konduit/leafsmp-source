const fs = require('node:fs')
const path = require('node:path')
const { runCheck, arena, command, waitFor, delay, Vec3 } = require('../lib')
const { layout } = require('../slot')

runCheck('LEAF-MOD-CONTAINERS', async bot => {
  const messages = () => fs.readFileSync(path.join(layout().dir, 'logs/LEAF-MOD-CONTAINERS.events.jsonl'), 'utf8')
    .trim().split('\n').filter(Boolean).map(JSON.parse).filter(e => e.type === 'chat').map(e => e.text)
  const failures = []
  async function expect(name, condition) {
    try { await waitFor(condition, 6000, name); console.log(`PASS ${name}`) }
    catch { failures.push(name); console.log(`FAIL ${name}`) }
  }
  const has = text => messages().some(s => s.includes(text))
  const count = (window, name) => window.containerItems().filter(i => i.name === name).reduce((n, i) => n + i.count, 0)
  // Opening a window and depositing can stall if the server refuses the click; bound it.
  const bounded = (promise, ms = 4000) => Promise.race([promise, delay(ms)])

  await arena(bot)
  await command(bot, 'clear @s')
  await command(bot, 'give @s minecraft:dirt 2')
  await command(bot, 'give @s minecraft:cobblestone 2')
  await command(bot, 'setblock 2 201 2 minecraft:chest')
  await waitFor(() => bot.blockAt(new Vec3(2, 201, 2))?.name === 'chest', 5000, 'chest placed')

  // 1. A player's dirt is vetoed by the mod; cobblestone goes in.
  const chest = await bot.openChest(bot.blockAt(new Vec3(2, 201, 2)))
  await bounded(chest.deposit(bot.registry.itemsByName.dirt.id, null, 1))
  await delay(1000)
  await expect('veto tells the player', () => has('container veto minecraft:chest at 2,201,2'))
  await expect('vetoed dirt stays out of the chest', () => count(chest, 'dirt') === 0)
  await bounded(chest.deposit(bot.registry.itemsByName.cobblestone.id, null, 1))
  await expect('cobblestone goes into the chest', () => count(chest, 'cobblestone') === 1)
  chest.close()
  await delay(500)

  // 2. A hopper holding dirt (placed by the server: a player's deposit would be
  // vetoed) keeps it, while the cobblestone a player puts in moves on.
  await command(bot, 'setblock 2 202 2 minecraft:air')
  await command(bot, 'setblock 2 202 2 minecraft:hopper[facing=down]{Items:[{Slot:0b,id:"minecraft:dirt",count:1}]}')
  await waitFor(() => bot.blockAt(new Vec3(2, 202, 2))?.name === 'hopper', 5000, 'hopper placed with dirt')
  await delay(1500)
  const hopper = await bot.openContainer(bot.blockAt(new Vec3(2, 202, 2)))
  await expect('hopper holds the dirt it was given', () => count(hopper, 'dirt') === 1)
  await bounded(hopper.deposit(bot.registry.itemsByName.cobblestone.id, null, 1))
  await delay(1500)
  hopper.close()
  await delay(2500)
  const kept = await bot.openContainer(bot.blockAt(new Vec3(2, 202, 2)))
  await expect('hopper keeps the vetoed dirt', () => count(kept, 'dirt') === 1)
  kept.close()
  const outside = await bot.openChest(bot.blockAt(new Vec3(2, 201, 2)))
  await expect('hopper moves cobblestone into the chest', () => count(outside, 'cobblestone') === 2)
  await expect('dirt never reaches the chest through the hopper', () => count(outside, 'dirt') === 0)
  outside.close()

  // 3. An item entity that falls into lava is removed with reason lava.
  await command(bot, 'setblock 9 201 9 minecraft:lava')
  await delay(500)
  await command(bot, 'summon minecraft:item 9.5 205 9.5 {Item:{id:"minecraft:cobblestone",count:1}}')
  await expect('lava removes the item entity', () => has('item removed reason=lava item=cobblestone at 9,201,9'))

  if (failures.length) throw new Error(failures.join('; '))
})
