// Legal movement under every movement check on setback (run with all keys = "setback"): the bot plays
// real physics through the cases that look like cheats, and the server must never teleport it.
const { Vec3 } = require('vec3')
const { runCheck, arena, delay, command, waitFor } = require('../lib')
const { watchSetbacks, flags } = require('./l17-lib')

runCheck('L17-LEGAL', async bot => {
  await arena(bot)
  const setbacks = watchSetbacks(bot)
  bot.on('death', () => console.log('DEATH at', bot.entity.position.toString()))
  const failures = []
  const heal = async () => { await command(bot, 'effect give @s minecraft:instant_health 1 5'); await delay(300); await command(bot, 'effect clear @s') }
  const controls = (...names) => { for (const c of ['forward', 'back', 'left', 'right', 'jump', 'sprint', 'sneak']) bot.setControlState(c, names.includes(c)) }
  let expected = 0
  const only = (process.env.L17_SCENARIOS || '').split(',').filter(Boolean)
  const scenario = async (name, body, { teleports = 0, settle = 600 } = {}) => {
    if (only.length && !only.some(o => name.includes(o))) return
    expected = 0
    const before = setbacks.length
    const t0 = Date.now()
    try {
      await body()
    } catch (e) { failures.push(`${name}: ${e.message}`); console.log(`ERROR ${name}: ${e.message}`) }
    controls()
    await delay(settle)
    const got = setbacks.slice(before).filter(e => e.at >= t0)
    // The server's own teleports (a /tp the scenario issued) are expected; any more is a setback.
    if (got.length > teleports + expected) {
      failures.push(`${name}: ${got.length - teleports - expected} unexpected server teleport(s), first at ${got[0].x.toFixed(2)},${got[0].y.toFixed(2)},${got[0].z.toFixed(2)}`)
      console.log(`FAIL ${name}: teleports=${got.length} expected=${teleports + expected}`)
      for (const e of got) console.log(`  teleport to ${e.x.toFixed(2)},${e.y.toFixed(2)},${e.z.toFixed(2)} at +${e.at - t0} ms`)
    } else console.log(`ok ${name}`)
    await command(bot, 'tp @s 0.5 201 0.5')
    await delay(700)
    await heal()
  }
  const tp = async (x, y, z) => { expected++; await command(bot, `tp @s ${x} ${y} ${z}`); await delay(700) }
  const face = async yaw => { await bot.look(yaw, 0, true) }

  await command(bot, 'gamemode survival @s')
  // A TNT blast at 2 blocks or a 20 block fall can kill on hard; the dying bot's respawn is two server teleports in
  // a row that this headless client mishandles, which is not movement. Survive them (an attribute, not an effect).
  await command(bot, 'attribute @s minecraft:max_health base set 200')
  await command(bot, 'effect clear @s')
  await delay(500)

  await scenario('sprint-jump on stone', async () => { await face(0); controls('forward', 'sprint', 'jump'); await delay(4000) })

  await scenario('timer: 3 s client stall, then a 35 tick catch-up burst', async () => {
    bot.physicsEnabled = false
    await delay(3000)
    for (let i = 0; i < 35; i++) bot._client.write('tick_end', {})
    await delay(800)
    bot.physicsEnabled = true
  })

  await command(bot, 'fill -6 200 -6 -3 200 -6 minecraft:blue_ice')
  await scenario('sprint-jump on blue ice', async () => { await tp(-5.5, 201, -5.5); await face(-90); controls('forward', 'sprint', 'jump'); await delay(2500) })

  await command(bot, 'fill 3 200 -6 6 200 -6 minecraft:soul_sand')
  await command(bot, 'fill 3 200 -4 6 200 -4 minecraft:honey_block')
  await scenario('soul sand and honey', async () => { await tp(3.5, 201, -5.5); await face(-90); controls('forward', 'sprint'); await delay(1500); await tp(3.5, 201.0, -3.5); await face(-90); controls('forward', 'jump'); await delay(1500) }, { teleports: 0 })

  await scenario('wind charge launch (no effects)', async () => {
    await tp(0.5, 201, 0.5)
    await command(bot, 'summon minecraft:wind_charge 0.5 201.0 0.5 {Motion:[0.0,-1.0,0.0]}')
    await delay(6000)
  })

  await scenario('tnt knockback', async () => {
    await tp(0.5, 201, 0.5)
    await command(bot, 'summon minecraft:tnt 2.5 201 0.5 {fuse:1}')
    await delay(5000)
  })

  await command(bot, 'fill -2 200 2 2 200 6 minecraft:slime_block')
  await scenario('slime bounce from 20 blocks', async () => {
    await tp(0.5, 221, 4.5)
    await delay(9000)
  })

  await command(bot, 'fill 6 201 -2 6 215 2 minecraft:stone')
  await command(bot, 'fill 5 201 0 5 214 0 minecraft:ladder[facing=west]')
  await scenario('ladder climb and hang', async () => {
    await tp(4.5, 201, 0.5)
    await face(-90)
    controls('forward'); await delay(3500)
    controls('sneak'); await delay(7000)
  })

  await command(bot, 'setblock -3 205 -3 minecraft:cobweb')
  await scenario('stand in a cobweb 7 s', async () => { await tp(-2.5, 205, -2.5); await delay(7000) })

  await command(bot, 'fill 2 199 2 6 199 6 minecraft:stone')
  await command(bot, 'fill 2 200 2 6 200 6 minecraft:water')
  await command(bot, 'setblock 4 200 4 minecraft:oak_slab[type=top,waterlogged=true]')
  await scenario('stand on a waterlogged slab 7 s (Jesus)', async () => { await tp(4.5, 201.0, 4.5); await delay(7500) })
  // Swim across the middle of the pool: its edges are one block walls the bot's own physics argues with.
  await scenario('swim in water 4 s', async () => { await tp(4.5, 201.5, 5.5); await face(0); controls('forward', 'jump'); await delay(1200); controls(); await delay(2500) })

  await command(bot, 'fill -7 201 6 -7 207 6 minecraft:scaffolding')
  await scenario('sneak down scaffolding', async () => { await tp(-6.5, 208.5, 6.5); controls('sneak'); await delay(5000) })

  await scenario('effects: speed, jump boost, levitation, slow falling', async () => {
    await command(bot, 'effect give @s minecraft:speed 20 5')
    await command(bot, 'effect give @s minecraft:jump_boost 20 5')
    await face(0); controls('forward', 'sprint', 'jump'); await delay(3000); controls()
    await command(bot, 'effect clear @s')
    await command(bot, 'effect give @s minecraft:levitation 4 10')
    await delay(4500)
    await command(bot, 'effect clear @s')
    await command(bot, 'effect give @s minecraft:slow_falling 10 0')
    await delay(6000)
  })

  await scenario('boat on water, 8 s', async () => {
    await command(bot, 'tp @s 4.5 201 4.5'); await delay(700); expected++
    await command(bot, 'summon minecraft:oak_boat 4.5 200.5 3.5')
    const boat = await waitFor(() => Object.values(bot.entities).find(e => e.name === 'oak_boat'), 5000, 'boat did not appear')
    await delay(500)
    for (let i = 0; i < 3 && !bot.vehicle; i++) { await bot.lookAt(boat.position.offset(0, 0.3, 0), true); await delay(300); if (i % 2 === 0) await bot.activateEntityAt(boat, new Vec3(0, 0.3, 0)); else await bot.activateEntity(boat); await delay(1000) }
    if (!bot.vehicle) throw new Error('bot did not mount the boat')
    await delay(8000)
    bot.dismount()
    await command(bot, 'kill @e[type=minecraft:oak_boat]')
  }, { teleports: 1 })

  await scenario('standing on a boat in the water', async () => {
    await command(bot, 'summon minecraft:oak_boat 3.5 200.5 5.5')
    await delay(1000)
    await tp(3.5, 201.3, 5.5)
    await delay(7500)
    await command(bot, 'kill @e[type=minecraft:oak_boat]')
  })

  await scenario('teleport and far teleport', async () => {
    await command(bot, 'tp @s 8 201 8'); await delay(1200)
    await command(bot, 'tp @s -8 201 -8'); await delay(1200)
  }, { teleports: 2 })

  await scenario('timer: idle 5 s', async () => { await delay(5000) })

  if (failures.length) throw new Error(failures.join(' | '))
  console.log('PASS no legal movement was set back')
}, { timeoutMs: 420000 })
