const { runCheck, command, waitFor, delay, look, useItem } = require('../lib')
const { platform, assert, makeSections } = require('../tier2')
const { rule } = require('../nethermob')
const { joinSecond } = require('./combat-lib')

// Vanilla 26.3 (decompiled server-game.jar):
//  * Projectile.isPickable() = is(EntityTypeTags.REDIRECTABLE_PROJECTILE) = {fireball, wind_charge,
//    breeze_wind_charge}; Entity.canBeHitByProjectile() = isAlive && isPickable, so
//    Projectile.canHitEntity lets a thrown ender pearl hit a wind charge.
//  * Projectile.onHit(ENTITY) on a redirectable projectile calls
//    hitProjectile.deflect(AIM_DEFLECT, owner, owner, true, 1.0): the charge now flies along the
//    pearl owner's look vector; ThrownEnderpearl.onHit then teleports the owner to the pearl's
//    oldPosition (mid-air) and discards the pearl.
//  * AbstractWindCharge.canHitEntity rejects other wind charges, and a pearl is not pickable.
// Horizon does not simulate /summon-ed projectiles (they are inert entities), so the charge is a
// real one: a second player throws it head-on at the pearl thrower.
runCheck('PEARL-WIND-COMBO', async bot => {
  await platform(bot)
  await rule(bot, 'spawn_mobs', false)
  await command(bot, 'kill @e[type=!player]')
  await delay(800)
  const { section, finish } = makeSections(bot)
  const other = await joinSecond(bot)
  try {
    const chargeTrack = []
    const pearlTrack = []
    const sampler = setInterval(() => {
      const e = Object.values(bot.entities).find(x => x.name === 'wind_charge')
      if (e) chargeTrack.push({ at: Date.now(), x: e.position.x, y: e.position.y, z: e.position.z })
      const p = Object.values(bot.entities).find(x => x.name === 'ender_pearl')
      if (p) pearlTrack.push({ at: Date.now(), x: p.position.x, y: p.position.y, z: p.position.z })
    }, 10)
    const proj = e => ['ender_pearl', 'wind_charge'].includes(e.name)
    const trace = (kind, e) => proj(e) && bot.harnessEvent('projectile', { kind, name: e.name, id: e.id,
      x: e.position.x, y: e.position.y, z: e.position.z })
    bot.on('entitySpawn', e => trace('spawn', e))
    bot.on('entityMoved', e => trace('move', e))
    bot.on('entityGone', e => trace('gone', e))
    let teleports = []
    bot._client.on('position', p => teleports.push({ at: Date.now(), x: p.x, y: p.y, z: p.z }))

    await command(bot, 'gamemode creative L8Target')
    await command(bot, 'give L8Target minecraft:wind_charge 8')
    await waitFor(() => other.inventory.items().some(i => i.name === 'wind_charge'), 5000, 'second player got no wind charges')
    await command(bot, 'tp L8Target 0.5 201 -11.5')
    await waitFor(() => other.entity.onGround && Math.abs(other.entity.position.z + 11.5) < 0.3, 8000, 'second player did not settle')

    await section('pearl-hits-charge', async () => {
      await command(bot, 'clear @s')
      await command(bot, 'give @s minecraft:ender_pearl 4')
      await waitFor(() => bot.inventory.items().some(i => i.name === 'ender_pearl'), 5000, 'pearls not received')
      await command(bot, 'tp @s 0.5 201 0.5')
      await waitFor(() => bot.entity.onGround && Math.abs(bot.entity.position.z - 0.5) < 0.3, 5000, 'bot did not settle')
      await look(bot, 0, 0) // yaw 0 = facing -z, toward the second player
      await look(other, Math.PI, 0) // facing +z, toward the pearl thrower
      await delay(600)
      teleports = []
      chargeTrack.length = 0
      pearlTrack.length = 0
      const thrownAt = Date.now()
      // The charge is thrown first (it needs ~4 ticks to arrive), the pearl right after: they meet in mid-air.
      await useItem(other, 'wind_charge')
      await useItem(bot, 'ender_pearl')
      await waitFor(() => chargeTrack.length > 0, 2000, 'thrown wind charge not seen')
      const tp = await waitFor(() => teleports.find(t => t.at >= thrownAt), 3000,
        `pearl flew through the wind charge: no owner teleport within 3s of the throw (charge ${JSON.stringify(chargeTrack.filter((_, i) => i % 4 === 0).slice(0, 8))}, pearl ${JSON.stringify(pearlTrack.filter((_, i) => i % 4 === 0).slice(0, 8))}, packets=${JSON.stringify(teleports)})`)
      bot.harnessEvent('pearlTrack', { pearlTrack })
      bot.harnessEvent('pearlTeleport', { tp, afterMs: tp.at - thrownAt })
      // Pearl oldPosition is on the way to the charge: between the two throwers and above the platform (mid-air).
      assert(tp.z < -1 && tp.z > -10.5 && tp.y > 201.8,
        `teleport is not at the pearl/charge collision point: ${JSON.stringify(tp)}`)
      // AIM_DEFLECT: the charge now flies along the pearl owner's look (-z, toward the second player),
      // not back at the pearl thrower.
      await delay(600)
      const last = chargeTrack.at(-1)
      bot.harnessEvent('chargeRedirected', { first: chargeTrack[0], last, samples: chargeTrack.length })
      assert(last.z < tp.z - 1, `charge was not redirected along the owner's aim (-z): tp=${JSON.stringify(tp)} last=${JSON.stringify(last)}`)
    })
    clearInterval(sampler)
  } finally { other.end() }
  finish()
}, { timeoutMs: 150000 })
