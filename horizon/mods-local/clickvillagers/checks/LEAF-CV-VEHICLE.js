const { runCheck } = require('../lib')
const { setup, arena, command, waitFor, delay } = require('./cv-lib')
// Click Villagers step 5b: a villager head used on a boat or a minecart puts the villager in it.
runCheck('LEAF-CV-VEHICLE', async bot => {
  const t = setup(bot)
  await arena(bot)
  await command(bot, 'kill @e[type=minecraft:villager]')
  await command(bot, 'kill @e[type=minecraft:oak_boat]')
  await command(bot, 'kill @e[type=minecraft:minecart]')
  await command(bot, 'clear @s')
  await command(bot, 'gamemode survival @s')
  const failures = []
  const step = async (name, fn) => {
    try { await fn(); console.log(`PASS ${name}`) } catch (e) { failures.push(name); console.log(`FAIL ${name}: ${e.message}`) }
  }
  async function head() {
    const v = await t.summonLibrarian(-4.5, 0.5)
    await t.holdSlot(0)
    await t.interact(v)
    await waitFor(() => t.heads().length === 1, 5000, 'head')
    await delay(300)
    await t.holdSlot(0)
    await bot.equip(t.heads()[0], 'hand')
  }
  const useOn = vehicle => t.inReach(vehicle, async () => {
    await bot.lookAt(vehicle.position.offset(0, 0.3, 0), true)
    bot._client.write('use_entity', { target: vehicle.id, mouse: 2, sneaking: false, hand: 0, x: 0, y: 0.3, z: 0, location: { x: 0, y: 0.3, z: 0 } })
  })
  await step('a head on a boat seats the villager in it', async () => {
    await head()
    await command(bot, 'summon minecraft:oak_boat 3.5 201 3.5')
    const boat = await waitFor(() => Object.values(bot.entities).find(e => e.name === 'oak_boat'), 5000, 'boat')
    await useOn(boat)
    await waitFor(() => t.villagers().length === 1, 5000, 'villager')
    await delay(800)
    if (t.heads().length) throw new Error('head not consumed')
    const v = t.villagers()[0]
    if (v.position.distanceTo(boat.position) > 1.5) throw new Error(`villager ${v.position} not in boat ${boat.position}`)
    // (a boat on a stone floor does not take part in a push test; the cart below does)
  })
  await step('a head on a minecart seats the villager in it', async () => {
    await command(bot, 'kill @e[type=minecraft:villager]')
    await delay(300)
    await head()
    await command(bot, 'summon minecraft:minecart -3.5 201 3.5')
    const cart = await waitFor(() => Object.values(bot.entities).find(e => e.name === 'minecart'), 5000, 'minecart')
    await useOn(cart)
    await waitFor(() => t.villagers().length === 1, 5000, 'villager')
    await delay(1200)
    if (t.heads().length) throw new Error('head not consumed')
    const v = t.villagers()[0]
    if (v.position.distanceTo(cart.position) > 1.2) throw new Error(`villager ${v.position} not on the cart ${cart.position}`)
    // The cart is pushed: the villager goes with it.
    await command(bot, 'execute as @e[type=minecraft:minecart,limit=1] run data merge entity @s {Motion:[0.3d,0.0d,0.0d]}')
    await delay(1500)
    const cart2 = Object.values(bot.entities).find(e => e.name === 'minecart')
    const v2 = t.villagers()[0]
    if (v2.position.distanceTo(cart2.position) > 1.2) throw new Error(`villager ${v2.position} left the cart ${cart2.position}`)
  })
  await step('a head on a full boat still places the villager (next to it)', async () => {
    await command(bot, 'kill @e[type=minecraft:villager]')
    await command(bot, 'kill @e[type=minecraft:oak_boat]')
    await command(bot, 'kill @e[type=minecraft:minecart]')
    await delay(300)
    await command(bot, 'summon minecraft:oak_boat 3.5 201 3.5 {Passengers:[{id:"minecraft:villager"},{id:"minecraft:villager"}]}')
    await delay(800)
    const before = t.villagers().length
    await head()
    const boat = Object.values(bot.entities).find(e => e.name === 'oak_boat')
    await useOn(boat)
    await waitFor(() => t.villagers().length === before + 1, 5000, 'third villager placed')
    if (t.heads().length) throw new Error('head kept although the villager was placed')
  })
  if (failures.length) throw new Error(`failed: ${failures.join('; ')}`)
})
