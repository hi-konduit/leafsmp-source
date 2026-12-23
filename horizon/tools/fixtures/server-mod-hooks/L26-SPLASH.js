const { runCheck, command, waitFor, delay, connect } = require('../lib')
const { platform, clearInv } = require('../tier2')

// L26: splash / lingering / drunk potions on joined (guest) players. Each scenario is reported separately.
runCheck('L26-SPLASH', async bot => {
  const failures = []
  const effectId = (b, name) => b.registry.effectsArray.find(e => e.name.toLowerCase() === name || e.displayName?.toLowerCase() === name).id
  const effect = (b, name) => b.entity.effects[effectId(b, name)]
  async function scenario(name, fn) {
    try { await fn(); console.log(`PASS ${name}`) } catch (e) { failures.push(name); console.log(`FAIL ${name}: ${e.message}`) }
  }
  const potion = (item, id) => `minecraft:${item}[potion_contents={potion:"minecraft:${id}"}]`
  async function hold(b, name, item, id) {
    await command(b, 'effect clear @s'); await clearInv(b)
    await command(b, `give @s ${potion(item, id)}`)
    await waitFor(() => b.inventory.items().length > 0, 5000, 'give')
    await b.equip(b.inventory.items()[0], 'hand')
  }
  await platform(bot, { half: 14 })
  await command(bot, 'gamerule spawn_mobs false')
  await command(bot, 'gamemode survival @s')
  await command(bot, 'kill @e[type=!player]')
  await delay(500)

  await scenario('drink swiftness gives speed', async () => {
    await hold(bot, 'd', 'potion', 'swiftness')
    bot.activateItem(); await delay(2000); bot.deactivateItem()
    await waitFor(() => effect(bot, 'speed'), 3000, 'no speed after drinking')
  })
  await scenario('splash swiftness straight down at own feet', async () => {
    await hold(bot, 's', 'splash_potion', 'swiftness')
    await bot.look(0, -Math.PI / 2, true); bot.activateItem()
    await waitFor(() => effect(bot, 'speed'), 4000, 'no speed')
  })
  for (const pitch of [-0.4, -0.8, -1.2]) {
    await scenario(`splash swiftness thrown at pitch ${pitch} lands near self`, async () => {
      await command(bot, 'tp @s 0.5 201 0.5'); await delay(600)
      await hold(bot, 's', 'splash_potion', 'swiftness')
      await bot.look(0, pitch, true); await delay(200); bot.activateItem()
      await waitFor(() => effect(bot, 'speed'), 4000, 'no speed')
    })
  }
  await scenario('splash harming at own feet hurts', async () => {
    await command(bot, 'tp @s 0.5 201 0.5'); await delay(500)
    await command(bot, 'effect give @s minecraft:instant_health 1 3'); await delay(500)
    await hold(bot, 'h', 'splash_potion', 'harming')
    const before = bot.health
    await bot.look(0, -Math.PI / 2, true); bot.activateItem()
    await waitFor(() => bot.health < before, 4000, `health stayed ${bot.health}`)
  })
  await scenario('splash healing at own feet heals', async () => {
    await command(bot, 'damage @s 8 minecraft:generic'); await delay(800)
    await hold(bot, 'h', 'splash_potion', 'healing')
    const before = bot.health
    await bot.look(0, -Math.PI / 2, true); bot.activateItem()
    await waitFor(() => bot.health > before, 4000, `health stayed ${bot.health}`)
  })
  await scenario('lingering swiftness leaves a cloud that gives speed', async () => {
    await command(bot, 'tp @s 0.5 201 0.5'); await delay(500)
    await hold(bot, 'l', 'lingering_potion', 'swiftness')
    await bot.look(0, -Math.PI / 2, true); bot.activateItem()
    await waitFor(() => Object.values(bot.entities).some(e => e.name === 'area_effect_cloud'), 3000, 'no cloud')
    await waitFor(() => effect(bot, 'speed'), 8000, 'cloud gave no speed')
  })
  await scenario('splash at another player gives them the effect', async () => {
    const other = await connect(() => {}, 'L26Other')
    try {
      await command(bot, 'effect clear @a'); await command(bot, 'gamemode survival L26Other')
      await command(bot, 'tp L26Other 6.5 201 0.5'); await command(bot, 'tp @s 0.5 201 0.5'); await delay(1000)
      await hold(bot, 'o', 'splash_potion', 'swiftness')
      await bot.lookAt(other.entity.position.offset(0, 0.3, 0), true); await delay(200)
      bot.activateItem()
      await waitFor(() => effect(other, 'speed'), 4000, 'other player got no speed')
    } finally { other.end() }
  })
  const { Vec3 } = require('vec3')
  await scenario('real click: UseItemOn the floor then UseItem', async () => {
    await command(bot, 'tp @s 0.5 201 0.5'); await delay(500)
    await hold(bot, 's', 'splash_potion', 'swiftness')
    await bot.look(0, -Math.PI / 2, true); await delay(200)
    await bot.activateBlock(bot.blockAt(new Vec3(0, 200, 0)), new Vec3(0, 1, 0))
    bot.activateItem()
    await waitFor(() => effect(bot, 'speed'), 4000, 'no speed')
  })
  await scenario('offhand splash at own feet', async () => {
    await command(bot, 'tp @s 0.5 201 0.5'); await delay(500)
    await command(bot, 'effect clear @s'); await clearInv(bot)
    await command(bot, `item replace entity @s weapon.offhand with ${potion('splash_potion', 'swiftness')}`)
    await delay(500)
    await bot.look(0, -Math.PI / 2, true); bot.activateItem(true)
    await waitFor(() => effect(bot, 'speed'), 4000, 'no speed')
  })
  await scenario('stack of 3, sneaking, splash at own feet', async () => {
    await command(bot, 'effect clear @s'); await clearInv(bot)
    await command(bot, `give @s ${potion('splash_potion', 'swiftness')} 3`)
    await waitFor(() => bot.inventory.items().length > 0, 3000, 'give')
    await bot.equip(bot.inventory.items()[0], 'hand')
    bot.setControlState('sneak', true); await delay(300)
    await bot.look(0, -Math.PI / 2, true); bot.activateItem()
    await waitFor(() => effect(bot, 'speed'), 4000, 'no speed')
    bot.setControlState('sneak', false)
  })
  await scenario('nether: splash at own feet', async () => {
    await command(bot, 'execute in minecraft:the_nether run tp @s 0.5 201 0.5')
    await waitFor(() => /nether/.test(String(bot.game.dimension)), 30000, 'nether')
    bot.physicsEnabled = false; await delay(2500)
    await command(bot, 'execute in minecraft:the_nether run fill -3 199 -3 3 205 3 minecraft:air')
    await command(bot, 'execute in minecraft:the_nether run fill -3 199 -3 3 200 3 minecraft:netherrack')
    await command(bot, 'execute in minecraft:the_nether run tp @s 0.5 201 0.5')
    bot.physicsEnabled = true; await delay(1500)
    await hold(bot, 's', 'splash_potion', 'swiftness')
    await bot.look(0, -Math.PI / 2, true); bot.activateItem()
    await waitFor(() => effect(bot, 'speed'), 4000, 'no speed in nether')
    await command(bot, 'execute in minecraft:overworld run tp @s 0.5 201 0.5')
    await waitFor(() => /overworld/.test(String(bot.game.dimension)), 30000, 'overworld'); await delay(1500)
  })
  for (const floor of ['glass_pane', 'oak_slab[type=bottom]', 'oak_fence', 'chest', 'oak_trapdoor[open=false]']) {
    await scenario(`splash at own feet standing on ${floor} over a 6 block drop`, async () => {
      await command(bot, 'tp @s 0.5 201 0.5'); await delay(400)
      await command(bot, 'fill -3 205 -3 3 205 3 minecraft:air')
      await command(bot, `setblock 0 205 0 minecraft:${floor}`); await delay(300)
      await command(bot, 'tp @s 0.5 206 0.5'); await delay(900)
      await hold(bot, 's', 'splash_potion', 'swiftness')
      await bot.look(0, -Math.PI / 2, true); bot.activateItem()
      try { await waitFor(() => effect(bot, 'speed'), 3000, 'no speed') } finally {
        await command(bot, 'setblock 0 205 0 minecraft:air'); await command(bot, 'tp @s 0.5 201 0.5'); await delay(500) }
    })
  }
  await scenario('splash thrown straight at another player (direct hit) gives near full duration', async () => {
    const other = await connect(() => {}, 'L26Other2')
    try {
      await command(bot, 'gamemode survival L26Other2'); await command(bot, 'effect clear @a')
      await command(bot, 'tp L26Other2 4.5 201 0.5'); await command(bot, 'tp @s 0.5 201 0.5'); await delay(1200)
      await hold(bot, 'o', 'splash_potion', 'swiftness')
      await bot.lookAt(other.entity.position.offset(0, 1.0, 0), true); await delay(200)
      bot.activateItem()
      await waitFor(() => effect(other, 'speed'), 4000, 'other player got no speed')
      await delay(300)
      const d = effect(other, 'speed').duration
      console.log(`direct hit duration ${d}`)
      if (d < 3400) throw new Error(`direct hit duration only ${d} of 3600`)
    } finally { other.end() }
  })
  await scenario('splash thrown level at a player 2 blocks away is a direct hit (full duration)', async () => {
    const other = await connect(() => {}, 'L26Other3')
    try {
      await command(bot, 'gamemode survival L26Other3'); await command(bot, 'effect clear @a')
      await command(bot, 'tp L26Other3 2.5 201 0.5'); await command(bot, 'tp @s 0.5 201 0.5'); await delay(1500)
      await command(bot, 'give @s ' + potion('splash_potion', 'swiftness'))
      await delay(400)
      await bot.equip(bot.inventory.items()[0], 'hand')
      await bot.look(-Math.PI / 2, 0.0, true); await delay(200)
      bot.activateItem()
      await waitFor(() => effect(other, 'speed'), 4000, 'target got no speed')
      await delay(300)
      const d = effect(other, 'speed').duration
      console.log('direct level hit duration ' + d)
      if (d < 3500) throw new Error('not a direct hit: duration ' + d + ' of 3600')
    } finally { other.end() }
  })
  for (const mode of ['creative', 'adventure']) {
    await command(bot, `gamemode ${mode} @s`); await command(bot, 'tp @s 0.5 201 0.5'); await delay(600)
    await scenario(`${mode}: drink swiftness gives speed`, async () => {
      await hold(bot, 'd', 'potion', 'swiftness')
      bot.activateItem(); await delay(2000); bot.deactivateItem()
      await waitFor(() => effect(bot, 'speed'), 3000, 'no speed after drinking')
    })
    await scenario(`${mode}: splash swiftness at own feet gives speed`, async () => {
      await hold(bot, 's', 'splash_potion', 'swiftness')
      await bot.look(0, -Math.PI / 2, true); bot.activateItem()
      await waitFor(() => effect(bot, 'speed'), 4000, 'no speed')
    })
    await scenario(`${mode}: lingering swiftness cloud gives speed`, async () => {
      await hold(bot, 'l', 'lingering_potion', 'swiftness')
      await bot.look(0, -Math.PI / 2, true); bot.activateItem()
      await waitFor(() => effect(bot, 'speed'), 8000, 'cloud gave no speed')
    })
    await scenario(`${mode}: splash healing heals`, async () => {
      // Creative is invulnerable: hurt in survival, then switch.
      await command(bot, 'gamemode survival @s'); await command(bot, 'damage @s 8 minecraft:generic'); await delay(800)
      await command(bot, `gamemode ${mode} @s`); await delay(400)
      await hold(bot, 'h', 'splash_potion', 'healing')
      const before = bot.health
      await bot.look(0, -Math.PI / 2, true); bot.activateItem()
      await waitFor(() => bot.health > before, 4000, `health stayed ${bot.health}`)
    })
  }
  await command(bot, 'gamemode survival @s')
  // Live bug: a potion taken from the creative menu (SetCreativeModeSlot) arrived without its potion_contents.
  const POTION_STRENGTH = 34 // minecraft:potion registry id of strength in 26.x/1.21.11
  for (const mode of ['creative', 'survival']) {
    await scenario(`${mode}: creative-menu splash strength at own feet gives strength`, async () => {
      await command(bot, 'gamemode creative @s'); await command(bot, 'effect clear @s'); await clearInv(bot)
      bot._client.write('set_creative_slot', { slot: 36, item: {
        itemCount: 1, itemId: bot.registry.itemsByName.splash_potion.id, addedComponentCount: 1, removedComponentCount: 0,
        components: [{ type: 'potion_contents', data: Buffer.from([1, POTION_STRENGTH, 0, 0, 0]) }],
        removeComponents: [] } })
      await delay(800)
      let lines = []; const on = t => lines.push(t); bot.on('messagestr', on)
      await command(bot, 'data get entity @s Inventory')
      await delay(800); bot.removeListener('messagestr', on)
      if (!lines.some(t => t.includes('strength'))) throw new Error('server kept no potion_contents: ' + lines.join(' | ').slice(0, 300))
      await command(bot, `gamemode ${mode} @s`); await command(bot, 'tp @s 0.5 201 0.5'); await delay(500)
      bot.setQuickBarSlot(0); await delay(500)
      await bot.look(0, -Math.PI / 2, true); bot.activateItem()
      await waitFor(() => effect(bot, 'strength'), 4000, 'no strength')
    })
  }
  await command(bot, 'gamemode survival @s')
  for (const mode of ['survival']) {
    for (const id of ['night_vision', 'invisibility', 'leaping', 'fire_resistance', 'slowness', 'poison', 'regeneration', 'strength',
      'weakness', 'luck', 'slow_falling', 'water_breathing', 'turtle_master', 'strong_swiftness', 'long_swiftness', 'wind_charged', 'weaving', 'oozing', 'infested']) {
      await scenario(`${mode}: splash ${id} at own feet gives some effect`, async () => {
        await command(bot, `gamemode ${mode} @s`); await command(bot, 'tp @s 0.5 201 0.5'); await delay(400)
        await hold(bot, 's', 'splash_potion', id)
        await bot.look(0, -Math.PI / 2, true); bot.activateItem()
        await waitFor(() => Object.keys(bot.entity.effects).length > 0, 3000, 'no effect')
      })
    }
  }
  await command(bot, 'gamemode survival @s')
  await command(bot, 'gamerule spawn_mobs true')
  if (failures.length) throw new Error('failed: ' + failures.join('; '))
}, { timeoutMs: 240000 })
