const { runCheck } = require('../lib')
const { Vec3 } = require('vec3')
const L = require('./l18-lib')

// Leaf L18 line of sight, view cone and hitbox ray. An aura attacks without aiming and through walls. Players
// are hit by id; mobs are picked by the engine only after it has turned the attacker to them, so aim is
// unchecked for both.
//  * legal: an aimed hit at a player in the open always hurts, in every mode
//  * wall: a hit at a player behind two stone blocks hurts only when `sight` is not on `cancel`
//  * behind: a hit at a player (or an iron golem) behind the attacker hurts only when `cone` is not on `cancel`
//  * hitbox: a view 1.3 blocks off the target's side hurts only when `hitbox` is not on `cancel`
runCheck('L18-SIGHT', async bot => {
  await L.arena(bot)
  const { section, failures } = L.makeSections(bot)
  console.log('modes', JSON.stringify(L.modes()))
  const v = await L.victim(bot)
  const sel = '@e[tag=l18s,limit=1]'
  const clear = () => L.command(bot, 'fill -3 201 -6 3 204 6 minecraft:air')
  const south = () => bot.look(Math.PI, 0, true) // mineflayer yaw PI faces +z
  const refused = async (key, what, run) => {
    const cancel = L.expectCancel(key)
    const before = L.trips(bot.username, key)
    const r = await run()
    await L.delay(1100)
    const n = L.trips(bot.username, key) - before
    L.report(what, r.hurt === !cancel, `hurt=${r.hurt}, ${key}=${cancel ? 'cancel' : 'log'}, ${n} lines`)
    L.assert(r.hurt === !cancel, `${what}: hurt=${r.hurt}, ${key} is ${cancel ? 'cancel' : 'log'}`)
    L.assert(n > 0, `no ${key} line in the log for ${what}`)
  }

  await section('legal-in-the-open', async () => {
    await clear()
    const r = await L.strike(bot, v, [0.5, 201, 3.0])
    L.report('legal-aimed-hit', r.hurt, `${r.before} -> ${r.after}`)
    L.assert(r.hurt, 'an aimed hit with a clear view was refused')
  })
  await section('wall', async () => {
    await clear()
    await L.command(bot, 'fill -1 201 1 1 203 2 minecraft:stone')
    await L.delay(400)
    await refused('sight', 'wall-hit', () => L.strike(bot, v, [0.5, 201, 3.5]))
  })
  await section('behind', async () => {
    await clear()
    await L.delay(300)
    await refused('cone', 'behind-hit-player', async () => {
      await south()
      await L.delay(300)
      const p = await L.strike(bot, v, [0.5, 201, -3.0], { aim: false, face: new Vec3(0.5, 202.6, 5.5) })
      return p
    })
    await refused('cone', 'behind-hit-mob', async () => {
      const e = await L.spawnTarget(bot, 'l18s', 0.5, 201, -3.0)
      await bot.lookAt(new Vec3(0.5, 202.6, 5.5), true)
      await L.delay(1000)
      return L.hit(bot, e, sel, { aim: false })
    })
  })
  await section('hitbox', async () => {
    await clear()
    await L.delay(300)
    await refused('hitbox', 'hitbox-hit-player', () => L.strike(bot, v, [0.5, 201, 3.0], { face: new Vec3(2.0, 202.0, 3.5) }))
    await refused('hitbox', 'hitbox-hit-mob', async () => {
      const e = await L.spawnTarget(bot, 'l18s', 0.5, 201, 3.0)
      await bot.lookAt(e.position.offset(2.0, 0.9, 0), true)
      await L.delay(1000)
      return L.hit(bot, e, sel, { aim: false })
    })
  })
  await L.finish(bot, failures)
  console.log('PASS L18-SIGHT')
}, { timeoutMs: 300000 })
