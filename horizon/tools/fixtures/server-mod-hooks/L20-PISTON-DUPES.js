const { runCheck, command, waitFor, delay, Vec3 } = require('../lib')

// Leaf "no TNT / carpet / rail duplication" audit. Rows of pistons push and pull TNT, carpets and
// every kind of rail (loose, on stone, on slime, on honey), pulsed on a seeded random on/off pattern
// that includes 1-tick pulses (the timing the classic piston dupes rely on), with an opposing piston
// in the 'opposed' rows. After each row the number of blocks of the family plus the dropped items
// plus primed TNT must never exceed what was built (rails may break and drop: loss is fine,
// growth is a dupe). Prints `RESULT <row>: PASS|FAIL`.
runCheck('L20-PISTON-DUPES', async bot => {
  const lines = []
  bot.on('messagestr', s => lines.push(s))
  const Y = 201
  const PULSES = Number(process.env.L20_PISTON_PULSES ?? 24)
  let seed = Number(process.env.L20_PISTON_SEED ?? 20261030)
  const rnd = () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 2 ** 32 }
  const family = n => n === 'tnt' || n.endsWith('_carpet') || n.endsWith('rail')
  const results = []
  async function at(x, y, z, block) { await command(bot, `setblock ${x} ${y} ${z} ${block}`) }

  await command(bot, 'gamemode spectator @s')
  await command(bot, 'gamerule spawn_mobs false')
  await command(bot, 'tp @s 8.5 215 0.5')
  await delay(1500)

  function count(z) {
    let blocks = 0
    for (let x = -3; x <= 14; x++) for (let y = Y - 1; y <= Y + 3; y++) for (let dz = -2; dz <= 2; dz++) {
      const b = bot.blockAt(new Vec3(x, y, z + dz))
      if (b && family(b.name)) blocks++
    }
    let items = 0, primed = 0
    for (const e of Object.values(bot.entities)) {
      if (Math.abs(e.position.z - z) > 3.5 || e.position.x < -4 || e.position.x > 15) continue
      if (e.name === 'tnt') primed++
      if (e.name === 'item') {
        const it = e.getDroppedItem?.()
        if (it && family(it.name)) items += it.count
      }
    }
    return { blocks, items, primed, total: blocks + items + primed }
  }

  // cargo(x) -> [floor block, thing on top or null] for x = 1..n
  const ROWS = {
    'tnt-sticky': { piston: 'sticky_piston', cargo: ['tnt', 'tnt', 'slime_block', 'tnt', 'tnt', 'tnt'], built: 5 },
    'tnt-powered-in-line': { piston: 'sticky_piston', cargo: ['tnt', 'redstone_block', 'tnt', 'redstone_block', 'tnt'], built: 3, short: true },
    'tnt-opposed': { piston: 'sticky_piston', cargo: ['tnt', 'tnt', 'tnt', 'tnt'], built: 4, opposed: true },
    'carpet-on-slime': { piston: 'sticky_piston', cargo: ['slime_block', 'honey_block', 'slime_block', 'stone'], top: 'white_carpet', built: 4 },
    'carpet-loose': { piston: 'piston', cargo: ['white_carpet', 'white_carpet', 'red_carpet', 'white_carpet'], built: 4, opposed: true },
    'rail-on-stone': { piston: 'sticky_piston', cargo: ['stone', 'slime_block', 'stone', 'honey_block'], top: 'rail', built: 4 },
    'rail-mixed': { piston: 'sticky_piston', cargo: ['stone', 'stone', 'stone', 'stone'], tops: ['rail', 'powered_rail', 'detector_rail', 'activator_rail'], built: 4, opposed: true },
    'rail-loose': { piston: 'piston', cargo: ['rail', 'powered_rail', 'detector_rail', 'activator_rail'], built: 4 },
  }

  let row = 0
  for (const [name, spec] of Object.entries(ROWS)) {
    const z = -20 + row++ * 6
    try {
      await command(bot, `fill -4 ${Y - 1} ${z - 2} 15 ${Y + 3} ${z + 2} minecraft:air`)
      await command(bot, `fill -4 ${Y - 1} ${z - 2} 15 ${Y - 1} ${z + 2} minecraft:stone`)
      await command(bot, 'kill @e[type=minecraft:item]')
      await command(bot, 'kill @e[type=minecraft:tnt]')
      await at(0, Y, z, `minecraft:${spec.piston}[facing=east]`)
      const n = spec.cargo.length
      for (let i = 0; i < n; i++) {
        await at(1 + i, Y, z, `minecraft:${spec.cargo[i]}`)
        const top = spec.tops ? spec.tops[i] : spec.top
        if (top) await at(1 + i, Y + 1, z, `minecraft:${top}`)
      }
      const far = n + 2
      if (spec.opposed) await at(far, Y, z, `minecraft:${spec.piston}[facing=west]`)
      await delay(600)
      const before = count(z)
      console.log(`  [${name}] built: ${JSON.stringify(before)}`)
      let max = before.total
      for (let i = 0; i < PULSES; i++) {
        // 1..3 game-tick pulses and gaps, mostly shorter than a piston stroke.
        const on = 40 + Math.floor(rnd() * 4) * 50, off = 40 + Math.floor(rnd() * 4) * 50
        await at(-1, Y, z, 'minecraft:redstone_block')
        if (spec.opposed && rnd() < 0.7) await at(far + 1, Y, z, 'minecraft:redstone_block')
        await delay(on)
        await at(-1, Y, z, 'minecraft:air')
        if (spec.opposed) await at(far + 1, Y, z, 'minecraft:air')
        await delay(off)
        if (i % 5 === 4) max = Math.max(max, count(z).total)
        if (spec.short && i > 8) break // powered TNT burns; the first strokes are what matter
      }
      await delay(1200)
      const after = count(z)
      max = Math.max(max, after.total)
      const ok = max <= before.total
      console.log(`RESULT ${name}: ${ok ? 'PASS' : 'FAIL'} built=${before.total} max=${max} end=${JSON.stringify(after)}`)
      results.push([name, ok])
    } catch (e) {
      console.log(`RESULT ${name}: FAIL error: ${e.message}`)
      results.push([name, false])
    } finally {
      await command(bot, 'kill @e[type=minecraft:tnt]')
    }
  }
  const passed = results.filter(r => r[1]).length
  console.log(`SUMMARY ${passed}/${results.length} piston rows without duplication`)
  if (passed !== results.length) throw new Error(`duplication in: ${results.filter(r => !r[1]).map(r => r[0]).join(', ')}`)
})
