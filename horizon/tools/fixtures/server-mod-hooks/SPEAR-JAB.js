const { runCheck, command, waitFor, delay, look, assertConnected } = require('../lib')
const { platform, assert, makeSections } = require('../tier2')
const { rule } = require('../nethermob')
const { joinSecond, entityNumbers } = require('./combat-lib')

// Vanilla 26.3 (decompiled): a spear's quick stab is ServerboundPlayerActionPacket STAB (status 7 on
// the 1.21.11 wire that ViaProxy translates), handled as PiercingWeapon.attack:
//  * rejected when cannotAttackWithItem(stack, 5) (minimum_attack_charge 1: elapsed + 5 ticks must
//    reach the item's attack delay), so a settled spear refuses a second jab 100 ms later;
//  * every entity on the line from eye + 2 to eye + 4.5 (hitbox margin 0.125) is stabbed once:
//    Player.stabAttack = the attack damage attribute scaled by the charge (iron spear: 1 + 2 = 3),
//    knockback 0.4 then the weapon's own, 0.1 exhaustion, one durability per living target.
runCheck('SPEAR-JAB', async bot => {
  await platform(bot)
  await rule(bot, 'spawn_mobs', false)
  await rule(bot, 'natural_health_regeneration', false) // exact health arithmetic
  await command(bot, 'difficulty normal')
  await command(bot, 'kill @e[type=!player]')
  await delay(800)
  const { section, finish } = makeSections(bot)
  const other = await joinSecond(bot)
  const velocities = []
  other._client.on('entity_velocity', p => {
    if (p.entityId === other.entity.id) velocities.push({ at: Date.now(), velocity: p.velocity })
  })
  const jab = () => {
    bot._client.write('block_dig', { status: 7, location: { x: 0, y: 0, z: 0 }, face: 0, sequence: 0 })
    bot.harnessEvent('spearJab', { status: 7, slot: bot.quickBarSlot })
  }
  const spear = () => bot.inventory.items().find(i => i.name === 'iron_spear')
  const health = async selector => (await entityNumbers(bot, selector, ['Health'])).Health

  try {
    // The attacker: survival with a plain iron spear, facing -z.
    await command(bot, 'clear @s')
    await command(bot, 'give @s minecraft:iron_spear 1')
    await waitFor(spear, 5000, 'spear not received')
    await command(bot, 'gamemode survival @s')
    await command(bot, 'tp @s 0.5 201 0.5')
    await waitFor(() => bot.entity.onGround && Math.abs(bot.entity.position.z - 0.5) < 0.3, 8000, 'attacker did not settle')
    bot.setQuickBarSlot(spear().slot - 36)
    await look(bot, 0, 0)
    // The victim: a survival player 4 blocks out (inside the 2..4.5 line), full health.
    await command(bot, 'gamemode survival L8Target')
    await command(bot, 'effect give L8Target minecraft:instant_health 1 10 true')
    await command(bot, 'tp L8Target 0.5 201 -3.5')
    await waitFor(() => other.entity.onGround && Math.abs(other.entity.position.z + 3.5) < 0.3, 8000, 'victim did not settle')
    await delay(1500) // a fully charged jab, and the victim's spawn protection gone

    await section('jab-hurts-and-knocks-back-a-player', async () => {
      const before = await health('L8Target')
      const wearBefore = spear().durabilityUsed ?? 0
      const start = velocities.length
      jab()
      await delay(500)
      const after = await health('L8Target')
      bot.harnessEvent('jabPlayer', { before, after, velocities: velocities.slice(start), wearBefore })
      assert(Math.abs(before - after - 3) < 0.01, `the jab must do 3 damage (1 hand + 2 spear): health ${before} -> ${after}`)
      const knock = velocities.slice(start).find(v => v.velocity.z < -0.3)
      assert(knock, `the victim got no knockback away from the spear: ${JSON.stringify(velocities.slice(start))}`)
      // Hurt knockback 0.4, then the jab's own extra 0.4: (0.4 / 2 + 0.4) = 0.6 along the attacker's look.
      assert(Math.abs(knock.velocity.z + 0.6) < 0.15 && Math.abs(knock.velocity.x) < 0.15,
        `wrong jab knockback: ${JSON.stringify(knock)}`)
      assert((spear().durabilityUsed ?? 0) === wearBefore + 1, `a jab on one target costs one durability: ${wearBefore} -> ${spear().durabilityUsed}`)
    })

    await section('settled-spear-rejects-a-second-jab', async () => {
      await delay(1500)
      const before = await health('L8Target')
      jab()
      await delay(100)
      jab() // 2 ticks later: elapsed + 5 < the iron spear's 19 tick delay
      await delay(400)
      const after = await health('L8Target')
      bot.harnessEvent('jabTwice', { before, after })
      assert(Math.abs(before - after - 3) < 0.01, `only the first of two quick jabs may land: health ${before} -> ${after}`)
    })

    await section('jab-misses-beyond-reach-and-closer-than-the-minimum', async () => {
      await command(bot, 'tp L8Target 0.5 201 -6.5') // past the 4.5 reach
      await waitFor(() => Math.abs(other.entity.position.z + 6.5) < 0.3, 8000, 'victim did not move out')
      await delay(1500)
      let before = await health('L8Target')
      jab()
      await delay(400)
      assert(before === await health('L8Target'), 'a target 6 blocks out must not be hit')
      await command(bot, 'tp L8Target 0.5 201 -0.5') // inside the 2 block minimum reach
      await waitFor(() => Math.abs(other.entity.position.z + 0.5) < 0.3, 8000, 'victim did not move in')
      await delay(1500)
      before = await health('L8Target')
      jab()
      await delay(400)
      assert(before === await health('L8Target'), 'a target closer than the minimum reach must not be hit')
    })

    await section('jab-hits-an-armor-stand', async () => {
      await command(bot, 'tp L8Target 10.5 201 0.5')
      await command(bot, 'gamemode creative @s')
      await command(bot, 'summon minecraft:armor_stand 0.5 201 -3.5')
      const stand = await waitFor(() => Object.values(bot.entities).find(e => e.name === 'armor_stand'), 5000, 'armor stand not seen')
      await delay(1500)
      jab()
      await waitFor(() => !bot.entities[stand.id], 3000, 'jab did not break armor stand')
      await command(bot, 'gamemode survival @s')
    })

    await section('jab-hurts-a-mob-and-pierces-two-targets', async () => {
      await command(bot, 'tp L8Target 0.5 201 -4.2') // far target
      await waitFor(() => Math.abs(other.entity.position.z + 4.2) < 0.3, 8000, 'victim did not move')
      await command(bot, 'summon minecraft:villager 0.5 201 -2.6 {NoAI:1b,Silent:1b}') // near target on the same line
      await delay(1800)
      const mobBefore = await health('@e[type=minecraft:villager,sort=nearest,limit=1]')
      const playerBefore = await health('L8Target')
      jab()
      await delay(500)
      const mobAfter = await health('@e[type=minecraft:villager,sort=nearest,limit=1]')
      const playerAfter = await health('L8Target')
      bot.harnessEvent('jabPierce', { mobBefore, mobAfter, playerBefore, playerAfter })
      assert(Math.abs(mobBefore - mobAfter - 3) < 0.01, `the mob must take 3: ${mobBefore} -> ${mobAfter}`)
      assert(Math.abs(playerBefore - playerAfter - 3) < 0.01, `the jab pierces to the player behind the mob: ${playerBefore} -> ${playerAfter}`)
      await command(bot, 'kill @e[type=minecraft:villager]')
    })
  } finally { other.end() }
  assertConnected(bot)
  finish()
}, { timeoutMs: 170000 })
