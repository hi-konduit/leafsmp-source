const { runCheck } = require('../lib')
const L = require('./l18-lib')

// Leaf L18 reach. A Meteor "Reach" client attacks players up to 6 blocks away; a vanilla client picks at 3.0
// (entity_interaction_range) and the server adds a 0.5 margin. Mobs are already picked at 3.0 by the engine
// (it turns the attacker to the mob and picks), so the victim here is a second player, hit by id.
//  * legal: gaps of 1.0, 2.0, 3.0 and 3.4 (inside the margin) always hurt, in every mode
//  * cheat: gaps of 4.5 and 6.0 hurt only when the `reach` check is not on `cancel`, and the log flags them
//  * lag: a player teleported away is still hit by a packet sent 150 ms later (the attacker's client has not
//    seen it leave) and, with `reach` on cancel, no longer by one sent 1200 ms later
runCheck('L18-REACH', async bot => {
  await L.arena(bot)
  const { section, failures } = L.makeSections(bot)
  const cancel = L.expectCancel('reach')
  console.log('modes', JSON.stringify(L.modes()))
  const v = await L.victim(bot)
  // The victim's box is 0.3 each side of its centre: the gap from the attacker's centre to its near face.
  const at = gap => [0.5, 201, 0.5 + gap + 0.3]

  await section('legal-reach', async () => {
    for (const d of [1.0, 2.0, 3.0, 3.4]) {
      const r = await L.strike(bot, v, at(d))
      L.report(`legal-reach-${d}`, r.hurt, `${r.before} -> ${r.after}`)
      L.assert(r.hurt, `a legal hit at ${d} blocks was refused (${r.before} -> ${r.after})`)
    }
  })
  await section('long-reach', async () => {
    const before = L.trips(bot.username, 'reach')
    for (const d of [4.5, 6.0]) {
      const r = await L.strike(bot, v, at(d))
      L.report(`long-reach-${d}`, r.hurt === !cancel, `hurt=${r.hurt} expected ${!cancel} (${r.before} -> ${r.after})`)
      L.assert(r.hurt === !cancel, `hit at ${d} blocks: hurt=${r.hurt}, reach is ${cancel ? 'cancel' : 'log'}`)
    }
    await L.delay(1200)
    const n = L.trips(bot.username, 'reach') - before
    L.report('long-reach-logged', n > 0, `${n} reach lines`)
    L.assert(n > 0, 'the server logged no reach line for a 6 block hit')
  })
  await section('lagged-target', async () => {
    const near = at(2.0)
    const away = [0.5, 201, 9.5]
    const run = async gap => {
      await L.command(bot, `effect give ${v.name} minecraft:instant_health 1 10 true`)
      await L.command(bot, `tp ${v.name} ${near.map(L.coord).join(' ')}`)
      await L.waitFor(() => v.bot.entity.onGround && Math.abs(v.bot.entity.position.z - near[2]) < 0.4, 20000, 'target did not settle')
      await L.delay(1500)
      const e = bot.entities[v.bot.entity.id]
      await bot.lookAt(e.position.offset(0, 0.9, 0), true)
      await L.delay(200)
      const before = await L.health(bot, v.name)
      // Not awaited: the gap counts from the packet, so the server has moved the target 1-3 ticks before the hit.
      bot.chat(`/tp ${v.name} ${away.map(L.coord).join(' ')}`)
      await L.delay(gap)
      bot.attack(e)
      await L.delay(500)
      const after = await L.health(bot, v.name)
      return { before, after, hurt: before - after > 0.4 }
    }
    // /tp is handled on the tick after the chat packet: a packet 150 ms later is inside the window.
    const quick = await run(150)
    L.report('lagged-hit-within-window', quick.hurt, `${quick.before} -> ${quick.after}`)
    L.assert(quick.hurt, `a hit sent 150 ms after the target's teleport was refused (${quick.before} -> ${quick.after})`)
    const late = await run(1200)
    L.report('lagged-hit-after-window', late.hurt === !cancel, `hurt=${late.hurt} expected ${!cancel}`)
    L.assert(late.hurt === !cancel, `a hit 1200 ms after the target left: hurt=${late.hurt}, reach is ${cancel ? 'cancel' : 'log'}`)
  })
  await L.finish(bot, failures)
  console.log('PASS L18-REACH')
}, { timeoutMs: 240000 })
