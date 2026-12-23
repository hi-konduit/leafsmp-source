const { connect, runCheck, command, waitFor, delay, Vec3 } = require('../lib')
const { fillBox } = require('./l16-lib')

// Digging straight down into a hidden cave (L16): the cave is rock to a viewer
// until the shaft nears it, is real well before the player can see it (the
// reveal margin), the blocks the player digs are always real (no fake stone, no
// rubber band), and the player lands on the real cave floor.
const X0 = 1152, Y0 = 128, Z0 = 1024 // a 5x5x5 section mass (x 1152-1231, y 128-207, z 1024-1103)
runCheck('L16-DIG-INTO-CAVE', async bot => {
  const failures = []
  function verdict(name, ok, detail = '') {
    console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` ${detail}` : ''}`)
    if (!ok) failures.push(name)
  }
  await command(bot, 'gamemode creative @s')
  await command(bot, `tp @s ${X0 + 40} ${Y0 + 90} ${Z0 + 40}`)
  await delay(3000)
  await fillBox(bot, [X0, Y0, Z0], [X0 + 79, Y0 + 79, Z0 + 79], 'minecraft:stone')
  // A cave in the centre section (y 160-175), under the shaft at (cx, cz).
  const cx = X0 + 40, cz = Z0 + 40
  await command(bot, `fill ${cx - 4} 163 ${cz - 4} ${cx + 4} 167 ${cz + 4} minecraft:air`)
  await command(bot, `setblock ${cx + 2} 164 ${cz + 2} minecraft:chest`)
  await command(bot, `fill ${cx - 4} 163 ${cz - 4} ${cx - 3} 163 ${cz - 3} minecraft:lava`)
  await delay(1500)
  const air = new Vec3(cx, 166, cz)
  const floor = new Vec3(cx, 162, cz)

  const digger = await connect(() => {}, 'L16Digger')
  let forced = 0
  try {
    await command(bot, 'gamemode creative L16Digger') // stone breaks at once, like a player with a fast pick
    await command(bot, `tp L16Digger ${cx}.5 ${Y0 + 80} ${cz}.5`)
    await waitFor(() => Math.abs(digger.entity.position.y - (Y0 + 80)) < 3 && digger.blockAt(new Vec3(cx, Y0 + 79, cz))?.name === 'stone', 10000, 'digger on the mass')
    await delay(1500)
    verdict('cave is rock from the top', digger.blockAt(air)?.name === 'stone', `(${digger.blockAt(air)?.name})`)
    digger.on('forcedMove', () => { forced++ })
    let revealedAt = null
    let reachedCaveFloor = false
    let ghosts = 0
    // The shaft: the server breaks the block under the digger's feet (as a dig
    // does) each time the digger stands on solid ground, until it is in the cave.
    for (let i = 0; i < 120 && !reachedCaveFloor; i++) {
      const feet = digger.entity.position.floored()
      if (revealedAt === null && digger.blockAt(air)?.name === 'air') {
        revealedAt = digger.entity.position.y
        console.log(`REVEALED_AT_Y ${revealedAt.toFixed(1)} (cave top 168, ${(revealedAt - 168).toFixed(1)} blocks above)`)
      }
      if (digger.entity.position.y < 165.5 && digger.entity.onGround) { reachedCaveFloor = true; break }
      if (!digger.entity.onGround) { await delay(100); continue }
      const target = feet.offset(0, -1, 0)
      await command(bot, `setblock ${target.x} ${target.y} ${target.z} minecraft:air destroy`)
      // The digger must see the block gone: no ghost block.
      await waitFor(() => digger.blockAt(target)?.name === 'air', 3000, 'block gone').catch(() => { ghosts++ })
      await delay(250)
    }
    verdict('no ghost blocks while digging', ghosts === 0, `(${ghosts})`)
    verdict('cave revealed before the shaft got near', revealedAt !== null && revealedAt - 168 >= 10, `(at y ${revealedAt})`)
    verdict('bot reached the cave floor', reachedCaveFloor, `(y ${digger.entity.position.y.toFixed(2)})`)
    verdict('no rubber band while digging', forced === 0, `(forced moves: ${forced})`)
    verdict('cave floor is real', digger.blockAt(floor)?.name === 'stone' || digger.blockAt(floor)?.name === 'deepslate', `(${digger.blockAt(floor)?.name})`)
    await waitFor(() => digger.blockAt(new Vec3(cx + 2, 164, cz + 2))?.name === 'chest', 4000, 'chest').then(() => verdict('chest is real', true), () => verdict('chest is real', false))
    await waitFor(() => digger.blockAt(new Vec3(cx - 4, 163, cz - 4))?.name === 'lava', 4000, 'lava').then(() => verdict('lava is real', true), () => verdict('lava is real', false))
  } finally {
    digger.end()
    await fillBox(bot, [X0, Y0, Z0], [X0 + 79, Y0 + 79, Z0 + 79], 'minecraft:air')
  }
  if (failures.length) throw new Error(failures.join('; '))
}, { timeoutMs: 240000 })
