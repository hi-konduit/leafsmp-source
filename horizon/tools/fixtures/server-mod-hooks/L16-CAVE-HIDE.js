const { connect, runCheck, command, waitFor, delay, Vec3 } = require('../lib')
const { fillBox } = require('./l16-lib')

// Cave hiding (L16): a viewer outside a rock mass is sent the cave inside it as
// solid rock (blocks, block entities, light), and the real cave once the server
// opens a way in. The mass is 5x5x5 sections of stone in the open sky, with a cave
// in the section at the centre of it: the viewer's section joins and the one-section
// reveal margin reach two sections into the rock, so three sections separate the cave from air.
const X0 = 1024, Y0 = 128, Z0 = 1024
runCheck('L16-CAVE-HIDE', async bot => {
  const failures = []
  async function expect(name, condition, timeout = 8000) {
    try { await waitFor(condition, timeout, name); console.log(`PASS ${name}`) }
    catch { failures.push(name); console.log(`FAIL ${name}`) }
  }
  function verdict(name, ok, detail = '') {
    console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` ${detail}` : ''}`)
    if (!ok) failures.push(name)
  }
  await command(bot, 'gamemode creative @s')
  await command(bot, `tp @s ${X0 + 40} ${Y0 + 90} ${Z0 + 40}`)
  await delay(3000)
  // 5x5x5 sections of stone (x 1024-1103, y 128-207, z 1024-1103).
  await fillBox(bot, [X0, Y0, Z0], [X0 + 79, Y0 + 79, Z0 + 79], 'minecraft:stone')
  // The cave, in the section x 1056-1071, y 160-175, z 1056-1071: the centre of the mass.
  const cave = (x, y, z) => new Vec3(x, y, z)
  await command(bot, 'fill 1059 163 1059 1068 167 1068 minecraft:air')
  await command(bot, 'fill 1060 163 1060 1063 163 1063 minecraft:lava')
  await command(bot, 'fill 1065 163 1065 1067 163 1067 minecraft:water')
  await command(bot, 'setblock 1060 166 1060 minecraft:amethyst_block')
  await command(bot, 'setblock 1061 166 1060 minecraft:budding_amethyst')
  await command(bot, 'setblock 1066 163 1060 minecraft:stone')
  await command(bot, 'setblock 1066 164 1060 minecraft:rail')
  await command(bot, 'setblock 1059 164 1059 minecraft:torch')
  await command(bot, 'setblock 1064 164 1064 minecraft:chest{Items:[{Slot:0b,id:"minecraft:diamond",count:3}]}')
  await command(bot, 'setblock 1062 164 1066 minecraft:spawner')
  await command(bot, 'setblock 1058 165 1063 minecraft:diamond_ore') // on the cave wall
  await command(bot, 'setblock 1057 165 1063 minecraft:diamond_ore') // walled in
  await command(bot, 'setblock 1057 164 1057 minecraft:oak_planks') // an opaque structure block, buried
  await command(bot, 'setblock 1069 165 1057 minecraft:cobblestone')
  const probes = {
    air: cave(1059, 166, 1066), lava: cave(1061, 163, 1061), water: cave(1066, 163, 1066),
    amethyst: cave(1060, 166, 1060), budding: cave(1061, 166, 1060), rail: cave(1066, 164, 1060),
    torch: cave(1059, 164, 1059), chest: cave(1064, 164, 1064), spawner: cave(1062, 164, 1066),
    wallOre: cave(1058, 165, 1063), planks: cave(1057, 164, 1057), cobble: cave(1069, 165, 1057),
    enclosedOre: cave(1057, 165, 1063),
  }
  await delay(1500)

  // The observer logs in at spawn, then is moved to the open air beside the mass.
  const chunkEntities = []
  const viewer = await connect(b => {
    b._client.on('map_chunk', p => { if (p.x === 66 && p.z === 66) chunkEntities.push(...(p.blockEntities ?? [])) })
  }, 'L16Viewer')
  try {
    await command(bot, `tp L16Viewer ${X0 + 88}.5 ${Y0 + 40} ${Z0 + 40}.5`)
    await expect('viewer has the mass', () => viewer.blockAt(new Vec3(X0 + 70, Y0 + 40, Z0 + 40))?.name === 'stone')
    await delay(1500)
    // The sections of the cave are rock, whatever they held.
    for (const [name, p] of Object.entries(probes)) {
      const b = viewer.blockAt(p)
      verdict(`hidden ${name} is stone`, b?.name === 'stone', `(${b?.name})`)
    }
    verdict('no block entity in the hidden section', !chunkEntities.some(e => e.y >= 160 && e.y <= 175), JSON.stringify(chunkEntities.slice(0, 3)))
    const lit = viewer.blockAt(probes.lava)
    verdict('hidden light is dark', (lit?.light ?? 0) === 0 && (lit?.skyLight ?? 0) === 0, `(block ${lit?.light}, sky ${lit?.skyLight})`)
    const around = viewer.blockAt(probes.torch)
    verdict('torch light does not trace the cave', (around?.light ?? 0) === 0, `(${around?.light})`)

    // The server opens a tunnel from the east face into the cave: the viewer is sent the real cave.
    const t0 = Date.now()
    await command(bot, `fill 1069 164 1062 ${X0 + 79} 165 1063 minecraft:air`)
    await expect('cave air is revealed', () => viewer.blockAt(probes.air)?.name === 'air')
    const ms = Date.now() - t0
    console.log(`REVEAL_MS ${ms}`)
    verdict('reveal is quick (< 4 s)', ms < 4000, `(${ms} ms)`)
    await expect('lava revealed', () => viewer.blockAt(probes.lava)?.name === 'lava')
    await expect('water revealed', () => viewer.blockAt(probes.water)?.name === 'water')
    await expect('amethyst revealed', () => viewer.blockAt(probes.amethyst)?.name === 'amethyst_block')
    await expect('rail revealed', () => viewer.blockAt(probes.rail)?.name === 'rail')
    await expect('chest revealed', () => viewer.blockAt(probes.chest)?.name === 'chest')
    await expect('spawner revealed', () => viewer.blockAt(probes.spawner)?.name === 'spawner')
    await expect('wall ore revealed', () => viewer.blockAt(probes.wallOre)?.name === 'diamond_ore')
    await expect('buried planks revealed', () => viewer.blockAt(probes.planks)?.name === 'oak_planks')
    // The walled-in ore is still masked by anti-xray (L14), as stone.
    verdict('walled-in ore is stone', viewer.blockAt(probes.enclosedOre)?.name === 'stone', `(${viewer.blockAt(probes.enclosedOre)?.name})`)
    await expect('light is real again', () => (viewer.blockAt(probes.lava)?.light ?? 0) > 0)
    // A block changed in the revealed cave reaches the viewer.
    await command(bot, 'setblock 1063 166 1063 minecraft:glowstone')
    await expect('changes in the revealed cave are sent', () => viewer.blockAt(cave(1063, 166, 1063))?.name === 'glowstone')
  } finally {
    viewer.end()
    await fillBox(bot, [X0, Y0, Z0], [X0 + 79, Y0 + 79, Z0 + 79], 'minecraft:air')
  }
  if (failures.length) throw new Error(failures.join('; '))
}, { timeoutMs: 240000 })
