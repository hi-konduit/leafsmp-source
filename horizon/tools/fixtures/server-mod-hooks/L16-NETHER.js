const { connect, runCheck, command, waitFor, delay, Vec3 } = require('../lib')
const { fillBox } = require('./l16-lib')

// Nether (L16): a player in a cavern sees all of it, a sealed pocket in the
// netherrack above it stays rock. The Nether has no sky, so every section is a
// candidate for hiding; the open cavern is real through the section joins.
const X0 = 2048, Y0 = 64, Z0 = 2048 // netherrack x 2048-2095, y 64-175, z 2048-2095
const IN = 'execute in minecraft:the_nether run '
runCheck('L16-NETHER', async bot => {
  const failures = []
  function verdict(name, ok, detail = '') {
    console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` ${detail}` : ''}`)
    if (!ok) failures.push(name)
  }
  await command(bot, 'gamemode creative @s')
  await command(bot, `${IN}tp @s ${X0 + 24} ${Y0 + 20} ${Z0 + 24}`)
  await delay(4000)
  // 3x7x3 sections of netherrack (y 64-175).
  await fillBox(bot, [X0, 64, Z0], [X0 + 47, 175, Z0 + 47], 'minecraft:netherrack', IN)
  // The cavern: the middle column, y 80-111 (two sections), 16x32x16 of air, with a lava
  // pit cut into its floor (lava on the floor would flow to the viewer).
  await command(bot, `${IN}fill ${X0 + 16} 80 ${Z0 + 16} ${X0 + 31} 111 ${Z0 + 31} minecraft:air`)
  await command(bot, `${IN}fill ${X0 + 18} 79 ${Z0 + 18} ${X0 + 20} 79 ${Z0 + 20} minecraft:lava`)
  // A sealed pocket three sections above the cavern (y 144-159): air, lava, a chest, a spawner.
  await command(bot, `${IN}fill ${X0 + 20} 148 ${Z0 + 20} ${X0 + 26} 152 ${Z0 + 26} minecraft:air`)
  await command(bot, `${IN}fill ${X0 + 21} 148 ${Z0 + 21} ${X0 + 23} 148 ${Z0 + 23} minecraft:lava`)
  await command(bot, `${IN}setblock ${X0 + 25} 149 ${Z0 + 25} minecraft:chest`)
  await command(bot, `${IN}setblock ${X0 + 24} 149 ${Z0 + 20} minecraft:spawner`)
  await delay(1500)
  const far = new Vec3(X0 + 30, 100, Z0 + 30)
  const cavernLava = new Vec3(X0 + 19, 79, Z0 + 19)
  const pocketAir = new Vec3(X0 + 24, 151, Z0 + 24)
  const pocketLava = new Vec3(X0 + 22, 148, Z0 + 22)
  const pocketChest = new Vec3(X0 + 25, 149, Z0 + 25)
  const pocketSpawner = new Vec3(X0 + 24, 149, Z0 + 20)

  const viewer = await connect(() => {}, 'L16Nether')
  try {
    await command(bot, `${IN}tp L16Nether ${X0 + 30}.5 81 ${Z0 + 18}.5`)
    await waitFor(() => String(viewer.game.dimension).endsWith('the_nether'), 15000, 'viewer in the nether')
    await waitFor(() => viewer.blockAt(far) !== null, 30000, 'nether chunks')
    await delay(2500)
    console.log(`DETAIL dim=${viewer.game.dimension} minY=${viewer.game.minY} height=${viewer.game.height} pos=${viewer.entity.position} far=${viewer.blockAt(far)} chunkCols=${Object.keys(viewer.world.async?.columns ?? {}).length}`)
    verdict('cavern is real (far air)', viewer.blockAt(far)?.name === 'air', `(${viewer.blockAt(far)?.name})`)
    verdict('cavern lava is real', viewer.blockAt(cavernLava)?.name === 'lava', `(${viewer.blockAt(cavernLava)?.name})`)
    verdict('roof pocket air is rock', viewer.blockAt(pocketAir)?.name === 'netherrack', `(${viewer.blockAt(pocketAir)?.name})`)
    verdict('roof pocket lava is rock', viewer.blockAt(pocketLava)?.name === 'netherrack', `(${viewer.blockAt(pocketLava)?.name})`)
    verdict('roof pocket chest is rock', viewer.blockAt(pocketChest)?.name === 'netherrack', `(${viewer.blockAt(pocketChest)?.name})`)
    verdict('roof pocket spawner is rock', viewer.blockAt(pocketSpawner)?.name === 'netherrack', `(${viewer.blockAt(pocketSpawner)?.name})`)
    // The server digs from the cavern roof up into the pocket: it is revealed.
    await command(bot, `${IN}fill ${X0 + 24} 112 ${Z0 + 24} ${X0 + 24} 147 ${Z0 + 24} minecraft:air`)
    await waitFor(() => viewer.blockAt(pocketAir)?.name === 'air', 6000, 'pocket revealed').then(() => verdict('pocket revealed after opening', true), () => verdict('pocket revealed after opening', false))
    await waitFor(() => viewer.blockAt(pocketChest)?.name === 'chest', 4000, 'chest').then(() => verdict('pocket chest revealed', true), () => verdict('pocket chest revealed', false))
  } finally {
    viewer.end()
    await fillBox(bot, [X0, 64, Z0], [X0 + 47, 175, Z0 + 47], 'minecraft:air', IN)
    // The harness bot is in the Nether too: bring it back for the checks that follow.
    await command(bot, 'execute in minecraft:overworld run tp @s 0 120 0')
    await waitFor(() => !String(bot.game.dimension).endsWith('the_nether'), 15000, 'bot back in the overworld').catch(() => {})
    await delay(2000)
  }
  if (failures.length) throw new Error(failures.join('; '))
}, { timeoutMs: 240000 })
