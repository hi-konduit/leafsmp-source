const { runCheck, command, delay, Vec3 } = require('../lib')

// Vanilla Java TNT duper, built from vanilla blocks only (no mod logic): a sticky piston pushes a slime
// chain; the slime drags a powered-but-never-updated TNT and a dead coral wall fan. The fan has push
// reaction DESTROY, so it breaks while the piston holds the moving blocks, and the update from that
// break makes the old (still stored) TNT block prime while the moved TNT survives. Each stroke therefore
// yields one primed TNT without consuming the TNT block.
// `setblock ... strict` sends no neighbor updates, so the TNT sits next to its redstone block without priming (a raw write).
// Every cycle rebuilds the rig from one TNT block and fires one stroke. A stroke must leave the TNT block standing AND
// spawn a primed TNT (blocks + primed > 1). Prints `RESULT ...`; fails if any stroke did not duplicate.
runCheck('L20-TNT-DUPER', async bot => {
  const FAN = process.env.DUPER_FAN ?? 'dead_tube_coral_wall_fan[facing=north,waterlogged=false]'
  const CYCLES = Number(process.env.DUPER_CYCLES ?? 6)
  const Y = 201, X0 = 500, Z = 500   // outside the spawn protected zones, which block pistons
  const at = (dx, dy, dz, b, strict = false) => command(bot, `setblock ${X0 + dx} ${Y + dy} ${Z + dz} minecraft:${b}${strict ? ' strict' : ''}`)
  await command(bot, 'gamemode spectator @s')
  await command(bot, 'gamerule spawn_mobs false')
  await command(bot, 'gamerule pause-when-empty false').catch(() => {})
  await command(bot, `tp @s ${X0 + 4}.5 ${Y + 12} ${Z}.5`)
  await delay(2500)
  await command(bot, `fill ${X0 - 3} ${Y - 3} ${Z - 5} ${X0 + 12} ${Y + 6} ${Z + 5} minecraft:air`)
  await command(bot, `fill ${X0 - 3} ${Y - 3} ${Z - 5} ${X0 + 12} ${Y - 3} ${Z + 5} minecraft:stone`)
  await command(bot, 'kill @e[type=minecraft:item]')
  await command(bot, 'kill @e[type=minecraft:tnt]')
  await delay(500)

  const tntBlocks = () => {
    let n = 0
    for (let x = X0 - 3; x <= X0 + 12; x++) for (let y = Y - 3; y <= Y + 3; y++) for (let z = Z - 4; z <= Z + 4; z++) {
      const b = bot.blockAt(new Vec3(x, y, z)); if (b && b.name === 'tnt') n++
    }
    return n
  }
  const primed = () => Object.values(bot.entities).filter(e => e.name === 'tnt' && Math.abs(e.position.z - Z) < 8).length

  // Rig (relative to the piston at 0,0,0; piston faces east): the unit-test rig tnt_duper_3856_piston_keeps_original...
  async function build() {
    await command(bot, `fill ${X0 - 3} ${Y - 3} ${Z - 5} ${X0 + 12} ${Y + 6} ${Z + 5} minecraft:air`)
    await command(bot, 'kill @e[type=minecraft:item]')
    await command(bot, 'kill @e[type=minecraft:tnt]')
    await at(0, 0, 0, 'sticky_piston[facing=east]')
    await at(1, 0, 0, 'slime_block')
    await at(2, 0, 0, 'slime_block')
    await at(2, -1, 0, 'slime_block')
    await at(2, -1, -1, 'tnt')
    await at(2, 0, -1, FAN)
    await at(2, -1, -2, 'redstone_block', true)   // powers the TNT; placed after it, so the TNT is never updated
    await delay(1500)
  }

  const results = []
  for (let i = 1; i <= CYCLES; i++) {
    await build()
    const built = { blocks: tntBlocks(), primed: primed() }
    if (built.blocks !== 1 || built.primed !== 0) throw new Error(`cycle ${i}: rig did not build as one unprimed TNT block: ${JSON.stringify(built)}`)
    await at(-1, 0, 0, 'redstone_block')            // extend: the slime chain moves, the fan breaks
    await delay(1500)
    const after = { blocks: tntBlocks(), primed: primed() }
    const ok = after.blocks >= 1 && after.primed >= 1
    console.log(`  cycle ${i}: built=${JSON.stringify(built)} after-stroke=${JSON.stringify(after)} total-TNT=${after.blocks + after.primed} ${ok ? 'DUPED' : 'no dupe'}`)
    results.push({ ok, total: after.blocks + after.primed })
  }
  await command(bot, 'kill @e[type=minecraft:tnt]')
  const passed = results.filter(r => r.ok).length
  console.log(`RESULT tnt-duper: ${passed === CYCLES ? 'PASS' : 'FAIL'} ${passed}/${CYCLES} strokes turned 1 TNT block into block + primed TNT (fan=${FAN})`)
  if (passed !== CYCLES) throw new Error('some strokes did not duplicate TNT')
})
