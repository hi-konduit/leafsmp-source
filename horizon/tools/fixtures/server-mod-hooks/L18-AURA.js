const { runCheck } = require('../lib')
const { Vec3 } = require('vec3')
const L = require('./l18-lib')

// Leaf L18 kill aura, busy hands and criticals.
//  * multi-target: two targets hit in two client ticks (a tick_end between) both hurt in every mode; two
//    targets hit with no tick_end between (an aura's burst) lose the second only on `multi-target` cancel
//  * busy: hitting while eating a golden apple or with a chest open is refused only on `busy` cancel;
//    stopping the meal and hitting in the same tick, and hitting after the meal, always hurt
//  * critical: a real jump-and-fall crit always lands (1.5x); two position packets that fake a fall while the
//    bot stands on stone give the crit only when `critical` is not on `cancel`
runCheck('L18-AURA', async bot => {
  await L.arena(bot)
  const { section, failures } = L.makeSections(bot)
  console.log('modes', JSON.stringify(L.modes()))
  const tickEnd = () => bot._client.write('tick_end', {})

  await section('multi-target', async () => {
    const cancel = L.expectCancel('multi-target')
    // Two golems side by side; the view stays on the line between them (inside both hitbox margins), so only
    // the one-target-per-tick rule can tell the cheat from the player.
    // Bare hands: a sword's sweep would hurt the second golem by itself.
    const a = await L.spawnTarget(bot, 'l18a', -0.2, 201, 2.6)
    const b = await L.spawnTarget(bot, 'l18b', 1.2, 201, 2.6)
    await bot.lookAt(new Vec3(0.5, 202.0, 2.6), true)
    await L.delay(1500)
    const hp = async () => [await L.health(bot, '@e[tag=l18a,limit=1]'), await L.health(bot, '@e[tag=l18b,limit=1]')]
    const attack = e => bot._client.write('use_entity', { target: e.id, mouse: 1, sneaking: false, location: { x: 0, y: 0, z: 0 } })
    const h0 = await hp()
    // A player: one target, a client tick, the other target.
    tickEnd()
    attack(a)
    tickEnd()
    await L.delay(100)
    attack(b)
    tickEnd()
    await L.delay(700)
    const h1 = await hp()
    L.report('two-ticks-two-targets', h0[0] > h1[0] && h0[1] > h1[1], `${h0} -> ${h1}`)
    L.assert(h0[0] > h1[0] && h0[1] > h1[1], `a legal switch of target between two client ticks lost a hit: ${h0} -> ${h1}`)
    // An aura: both in the same client tick, nothing between the packets.
    await L.delay(1200)
    const before = L.logLines().filter(l => l.includes(`[anticheat] ${bot.username} multi-target `)).length
    tickEnd()
    attack(a)
    attack(b)
    await L.delay(700)
    const h2 = await hp()
    const secondHurt = h2[1] < h1[1]
    L.report('one-tick-two-targets', h2[0] < h1[0] && secondHurt === !cancel, `${h1} -> ${h2}, multi-target=${cancel ? 'cancel' : 'log'}`)
    L.assert(h2[0] < h1[0], 'the first target of the burst must always be hit')
    L.assert(secondHurt === !cancel, `second target of a burst: hurt=${secondHurt}, multi-target is ${cancel ? 'cancel' : 'log'}`)
    await L.delay(1100)
    L.assert(L.logLines().filter(l => l.includes(`[anticheat] ${bot.username} multi-target `)).length > before, 'no multi-target line in the log')
  })

  await section('criticals', async () => {
    const cancel = L.expectCancel('critical')
    await L.holdSword(bot)
    const e = await L.spawnTarget(bot, 'l18k', 0.5, 201, 2.8)
    const sel = '@e[tag=l18k,limit=1]'
    await bot.lookAt(e.position.offset(0, 0.9, 0), true)
    await L.delay(1500)
    const warm = await L.hit(bot, e, sel)
    const base = await L.hit(bot, e, sel, { wait: 1500 })
    console.log('INFO warm-up', warm.dealt, 'base', base.dealt)
    const p = bot.entity.position.clone()
    const send = (y, ground) => bot._client.write('position', { x: p.x, y, z: p.z, flags: { onGround: ground, hasHorizontalCollision: false } })
    const arc = async ys => { for (const y of ys) { send(p.y + y, false); await L.delay(55) } }
    const land = async () => { for (const y of [0.4, 0.1]) { send(p.y + y, false); await L.delay(55) } send(p.y, true); await L.delay(300) }
    let arcCritical = false
    bot.physicsEnabled = false
    try {
      // A real jump seen from the server: in the air at heights that are not a block's top, falling.
      await L.delay(1000)
      const before = await L.health(bot, sel)
      const arcTrips = L.trips(bot.username, 'critical')
      await arc([0.42, 0.75, 1.0, 1.08, 1.0, 0.84, 0.6])
      await L.delay(120)
      bot.attack(e)
      await L.delay(500)
      const real = before - await L.health(bot, sel)
      await land()
      // A legal hit must never lose its critical to the check: if the engine gives one for this arc with the
      // check off (the baseline run), it must be given with it on `cancel` too.
      console.log(`INFO real-critical: base ${base.dealt}, arc ${real} (${real > base.dealt * 1.3 ? 'critical' : 'no critical'})`)
      L.assert(real >= base.dealt, 'the hit in the arc must land')
      arcCritical = real > base.dealt * 1.3
      L.assert(L.trips(bot.username, 'critical') === arcTrips, 'the check fired on a hit in mid-air')
      // The packet critical: never off the ground, the feet at the block's top, the client claiming air. A few
      // tries: the engine needs the fall to register before the hit.
      const trips0 = L.trips(bot.username, 'critical')
      let landed = 0, crits = 0
      for (let i = 0; i < 3; i++) {
        await L.delay(1500)
        const h0 = await L.health(bot, sel)
        send(p.y + 0.0625, false)
        await L.delay(110)
        send(p.y, false)
        await L.delay(110)
        bot.attack(e)
        await L.delay(500)
        const dealt = h0 - await L.health(bot, sel)
        await land()
        if (dealt > 0) landed++
        if (dealt > base.dealt * 1.3) crits++
        console.log(`INFO packet-critical try ${i}: base ${base.dealt}, packets ${dealt}`)
      }
      await L.delay(1100)
      const tripped = L.trips(bot.username, 'critical') - trips0
      L.report('packet-critical-hits-land', landed === 3, `${landed} of 3 hits landed`)
      L.assert(landed === 3, 'a hit with faked fall packets must still land (only its critical is removed)')
      const viaGround = crits === 0 && L.serverGround()
      L.report('packet-critical', !(cancel && crits > 0) && (tripped > 0 || viaGround), `${viaGround && !tripped ? 'removed by the server ground bit (no_fall setback), ' : ''}crits ${crits}, ${tripped} critical lines, critical=${cancel ? 'cancel' : 'log'}, arc critical ${arcCritical}`)
      L.assert(!(cancel && crits > 0), 'critical is on cancel and a packet critical still landed')
      L.assert(tripped > 0 || viaGround, 'no critical line in the log for the packet criticals')
    } finally { bot.physicsEnabled = true }
  })

  // Hands busy: players are hit by id with no pick, so the victim is a second player.
  const v = await L.victim(bot)
  const at = [0.5, 201, 2.8]
  await section('busy-eating', async () => {
    const cancel = L.expectCancel('busy')
    await L.holdSword(bot)
    await L.command(bot, 'give @s minecraft:golden_apple 8')
    const apple = await L.waitFor(() => bot.inventory.items().find(i => i.name === 'golden_apple' && i.slot >= 36), 5000, 'apple')
    const before = L.trips(bot.username, 'busy')
    bot.setQuickBarSlot(apple.slot - 36)
    await L.delay(400)
    const r = await L.strike(bot, v, at, { pre: async () => { bot.activateItem(); await L.delay(300) } })
    bot.deactivateItem()
    L.report('hit-while-eating', r.hurt === !cancel, `hurt=${r.hurt}, busy=${cancel ? 'cancel' : 'log'}`)
    L.assert(r.hurt === !cancel, `a hit while eating: hurt=${r.hurt}, busy is ${cancel ? 'cancel' : 'log'}`)
    await L.delay(1100)
    L.assert(L.trips(bot.username, 'busy') > before, 'no busy line in the log for a hit while eating')
    // Stop eating and hit in the same tick: legal.
    const r2 = await L.strike(bot, v, at, { pre: async () => { bot.activateItem(); await L.delay(300); bot.deactivateItem() } })
    L.report('release-then-hit', r2.hurt, `${r2.before} -> ${r2.after}`)
    L.assert(r2.hurt, 'a hit sent right behind the release of the meal was refused')
    // After the meal (32 ticks), legal.
    const r3 = await L.strike(bot, v, at, { pre: async () => { bot.activateItem(); await L.delay(2400) } })
    L.report('hit-after-meal', r3.hurt, `${r3.before} -> ${r3.after}`)
    L.assert(r3.hurt, 'a hit after the meal finished was refused')
  })

  await section('busy-container', async () => {
    const cancel = L.expectCancel('busy')
    await L.holdSword(bot)
    await L.command(bot, 'setblock 3 201 0 minecraft:chest')
    const chest = await L.waitFor(() => bot.blockAt(new Vec3(3, 201, 0))?.name === 'chest' && bot.blockAt(new Vec3(3, 201, 0)), 5000, 'chest')
    let win
    const r = await L.strike(bot, v, at, { pre: async () => { win = await bot.openContainer(chest); await L.delay(700) } })
    L.report('hit-with-container-open', r.hurt === !cancel, `hurt=${r.hurt}, busy=${cancel ? 'cancel' : 'log'}`)
    L.assert(r.hurt === !cancel, `a hit with a chest open: hurt=${r.hurt}, busy is ${cancel ? 'cancel' : 'log'}`)
    bot.closeWindow(win)
    await L.delay(300)
    const r2 = await L.strike(bot, v, at, {})
    L.report('hit-after-closing', r2.hurt, `${r2.before} -> ${r2.after}`)
    L.assert(r2.hurt, 'a hit right after closing the chest was refused')
  })
  await L.finish(bot, failures)
  console.log('PASS L18-AURA')
}, { timeoutMs: 300000 })
