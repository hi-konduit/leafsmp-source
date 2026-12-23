const { runCheck, command, waitFor, delay, look, assertConnected } = require('../lib')
const { platform, assert, makeSections } = require('../tier2')
const { rule } = require('../nethermob')
const { joinSecond, entityNumbers } = require('./combat-lib')

// Vanilla 26.3 (enchantment/lunge.json + decompiled PiercingWeapon / ApplyEntityImpulse):
//  * every jab runs post_piercing_attack: change_item_damage 1, apply_exhaustion 4 * level, an impulse of
//    0.458 * level along the look flattened to the ground (coordinate_scale 1,0,1), a Lunge sound,
//    only when not riding / gliding / in water and (not in creative) food >= 7;
//  * the impulse is added to the server's movement and sent as ClientboundSetEntityMotion;
//  * the attribute map of a hotbar swap is only refreshed on the next living tick, so a swap and a
//    jab in the same packet batch use the previous item's attack damage / speed with the new stack's
//    enchantments - the PvP "lunge swap": jab, hold an empty hand for a moment, then swap back and jab.
runCheck('LUNGE', async bot => {
  await platform(bot)
  await rule(bot, 'spawn_mobs', false)
  await rule(bot, 'natural_health_regeneration', false) // exact health arithmetic
  await command(bot, 'difficulty normal')
  await command(bot, 'kill @e[type=!player]')
  await delay(800)
  const { section, finish } = makeSections(bot)
  const other = await joinSecond(bot)
  const velocities = []
  bot._client.on('entity_velocity', p => {
    const sample = { at: Date.now(), entityId: p.entityId, velocity: p.velocity }
    velocities.push(sample)
    bot.harnessEvent('velocityPacket', sample)
  })
  const select = slot => { bot.setQuickBarSlot(slot); bot.harnessEvent('select', { slot }) }
  const jab = () => {
    bot._client.write('block_dig', { status: 7, location: { x: 0, y: 0, z: 0 }, face: 0, sequence: 0 })
    bot.harnessEvent('spearJab', { status: 7, slot: bot.quickBarSlot })
  }
  // A swap and a jab arrive in one TCP segment, as a quick client sends them.
  const batch = actions => {
    bot._client.socket.cork()
    try { for (const action of actions) action() } finally { bot._client.socket.uncork() }
  }
  const rest = () => {
    const { x, y, z } = bot.entity.position
    bot._client.write('position', { x, y, z, onGround: true, flags: { onGround: true, hasHorizontalCollision: false } })
  }
  const spear = () => bot.inventory.items().find(i => i.name === 'iron_spear')
  const dashesSince = index => velocities.slice(index).filter(p => p.entityId === bot.entity.id && p.velocity.z > 0.3)
  const expectDash = async (index, level = 1) => {
    const packet = await waitFor(() => { assertConnected(bot); return dashesSince(index)[0] }, 2000,
      'the jab sent no Lunge velocity packet to the jabber')
    // 1.21.11 lpVec3 quantization is coarser than the server's floating point values.
    assert(Math.abs(packet.velocity.z - 0.458 * level) < 0.004, `Lunge ${level} impulse z: ${JSON.stringify(packet)}`)
    assert(Math.abs(packet.velocity.x) < 0.004 && Math.abs(packet.velocity.y) < 0.004,
      `a ground-flattened impulse must not move x or y: ${JSON.stringify(packet)}`)
    return packet
  }
  // A guest's live exhaustion is not in Horizon's /data get entity, so the cost is read in whole
  // saturation points: FoodData.tick turns each 4 exhaustion above 4 into one point, once per tick,
  // so N jabs of exhaustion 4 leave 4 behind and cost N - 1 points.
  const hunger = async () => entityNumbers(bot, '@s', ['foodLevel', 'foodSaturationLevel'])
  const wear = () => spear().durabilityUsed ?? 0

  try {
    await command(bot, 'clear @s')
    await command(bot, 'effect clear @s')
    await command(bot, 'give @s minecraft:iron_spear[minecraft:enchantments={"minecraft:lunge":1,"minecraft:sharpness":1,"minecraft:knockback":1}] 1')
    await waitFor(spear, 5000, 'Lunge spear not received')
    const spearSlot = spear().slot - 36
    const emptySlot = [...Array(9).keys()].find(i => !bot.inventory.slots[36 + i])
    assert(spearSlot >= 0 && spearSlot <= 8 && emptySlot !== undefined, 'the spear and an empty slot must be in the hotbar')
    await command(bot, 'gamemode survival @s')
    await command(bot, 'effect give @s minecraft:saturation 1 10 true')
    await command(bot, 'tp L8Target 9.5 201 -9.5') // well off the jab line (+z)
    await command(bot, 'tp @s 0.5 201 0.5')
    await waitFor(() => bot.entity.onGround && Math.abs(bot.entity.position.z - 0.5) < 0.3, 8000, 'jabber did not settle')
    await look(bot, Math.PI, 0) // Java yaw 0: facing +z
    select(spearSlot)
    await delay(1500)
    await command(bot, 'effect clear @s')
    bot.physicsEnabled = false // the bot's own movement simulation must not overwrite the measured impulse
    rest()

    await section('lunge-impulse-hunger-and-durability', async () => {
      const wearBefore = wear()
      const start = velocities.length
      jab()
      const first = await expectDash(start)
      bot.harnessEvent('lungeDash', { first })
      await delay(400)
      assert(wear() === wearBefore + 1, `a missed Lunge jab costs one durability: ${wearBefore} -> ${wear()}`)
    })

    await section('lunge-costs-four-exhaustion', async () => {
      await command(bot, 'effect give @s minecraft:saturation 1 10 true')
      await delay(1500)
      await command(bot, 'effect clear @s')
      rest()
      const before = await hunger()
      const jabs = 4
      for (let i = 0; i < jabs; i++) {
        rest()
        const start = velocities.length
        jab()
        await expectDash(start)
        await delay(1500)
      }
      const after = await hunger()
      bot.harnessEvent('lungeHunger', { before, after, jabs })
      // 4 exhaustion each, converted one saturation point per 4 above 4: with 0 or 4 left over from
      // before, four jabs cost 3 or 4 points (a cost of 0.1 per hit is not in play: nothing is hit).
      const drop = before.foodSaturationLevel - after.foodSaturationLevel
      assert(after.foodLevel === before.foodLevel && (drop === jabs - 1 || drop === jabs),
        `${jabs} Lunge I jabs (4 exhaustion each) must cost ${jabs - 1} or ${jabs} saturation points: ${JSON.stringify({ before, after })}`)
    })

    await section('settled-spear-rejects-a-second-jab', async () => {
      await delay(1500)
      rest()
      const wearBefore = wear()
      let start = velocities.length
      jab()
      await expectDash(start)
      start = velocities.length
      await delay(100)
      jab()
      await delay(300)
      assert(dashesSince(start).length === 0, 'a settled spear must refuse a jab 100 ms after the last')
      await delay(300)
      assert(wear() === wearBefore + 1, `the refused jab must cost no durability: ${wearBefore} -> ${wear()}`)
    })

    await section('empty-hand-swap-jab-is-fast', async () => {
      await delay(1500)
      rest()
      let start = velocities.length
      jab()
      const first = await expectDash(start)
      select(emptySlot)
      await delay(350)
      rest()
      start = velocities.length
      batch([() => select(spearSlot), jab])
      const second = await expectDash(start)
      const interval = second.at - first.at
      bot.harnessEvent('lungeSwapCombo', { first, second, interval })
      // A settled spear would refuse until 14 ticks (700 ms): the empty hand's speed 4 still rules.
      assert(interval < 650, `the swap jab must come inside the fast cooldown window: ${interval} ms`)
    })

    await section('swap-jab-hits-with-old-damage-new-enchantments', async () => {
      await delay(1500)
      await command(bot, 'kill @e[type=minecraft:villager]')
      await command(bot, 'summon minecraft:villager 0.5 201 3.5 {NoAI:1b,Silent:1b}')
      await waitFor(() => Object.values(bot.entities).find(e => e.name === 'villager' &&
        e.position.distanceTo(bot.entity.position) < 6), 5000, 'villager target not observed')
      const target = Object.values(bot.entities).find(e => e.name === 'villager')
      const selector = '@e[type=minecraft:villager,sort=nearest,limit=1]'
      const before = (await entityNumbers(bot, selector, ['Health'])).Health
      select(emptySlot)
      await delay(500)
      rest()
      const wearBefore = wear()
      const start = velocities.length
      batch([() => select(spearSlot), jab])
      await expectDash(start)
      const knock = await waitFor(() => velocities.slice(start).find(p => p.entityId === target.id && p.velocity.z > 0.5), 2500,
        'the villager got no knockback')
      const after = (await entityNumbers(bot, selector, ['Health'])).Health
      bot.harnessEvent('lungeSwapHit', { before, after, knock, wearBefore, wearAfter: wear() })
      // The empty hand's attack damage 1 plus the spear's Sharpness I (+1): 2, not the spear's own 3 + 1.
      assert(Math.abs(before - after - 2) < 0.001, `swap-jab damage must be 2: ${before} -> ${after}`)
      // The spear damage type is in #minecraft:no_knockback (data/minecraft/tags/damage_type), so the hurt itself pushes
      // nothing: the jab's 0.4 (causeExtraKnockback), then Knockback I's 0.5: (0.4 / 2 + 0.5) = 0.7.
      assert(Math.abs(knock.velocity.z - 0.7) < 0.05 && Math.abs(knock.velocity.x) < 0.05, `wrong jab knockback: ${JSON.stringify(knock.velocity)}`)
      assert(wear() === wearBefore + 2, `a hit costs the weapon one durability plus Lunge's one: ${wearBefore} -> ${wear()}`)
      await command(bot, 'kill @e[type=minecraft:villager]')
    })

    await section('swap-jab-hits-a-player', async () => {
      bot.physicsEnabled = true
      await command(bot, 'gamemode survival L8Target')
      await command(bot, 'effect give L8Target minecraft:instant_health 1 10 true')
      await command(bot, 'effect give @s minecraft:saturation 1 10 true')
      await command(bot, 'tp @s 0.5 201 0.5')
      await command(bot, 'tp L8Target 0.5 201 4.0')
      await waitFor(() => bot.entity.onGround && Math.abs(bot.entity.position.z - 0.5) < 0.3 &&
        other.entity.onGround && Math.abs(other.entity.position.z - 4.0) < 0.3, 8000, 'players did not settle')
      await look(bot, Math.PI, 0)
      await delay(1500)
      bot.physicsEnabled = false
      const before = (await entityNumbers(bot, 'L8Target', ['Health'])).Health
      select(emptySlot)
      await delay(500)
      rest()
      const start = velocities.length
      batch([() => select(spearSlot), jab])
      await expectDash(start)
      await delay(400)
      const after = (await entityNumbers(bot, 'L8Target', ['Health'])).Health
      bot.harnessEvent('lungeSwapHitPlayer', { before, after })
      assert(Math.abs(before - after - 2) < 0.001, `swap-jab damage on a player must be 2: ${before} -> ${after}`)
    })
  } finally { bot.physicsEnabled = true; other.end() }
  assertConnected(bot)
  finish()
}, { timeoutMs: 175000 })
