const { connect, runCheck, command, waitFor, delay, Vec3 } = require('../lib')

// Y-mask (L22 launch mask): a viewer at feet y >= 16 is sent deepslate for every block
// below y=16 (whatever the server holds there); below 16 it gets the real blocks only in a
// diamond of radius 2 chunks around its chunk, and is sent them as deepslate again when it
// leaves the diamond or goes back up (hysteresis: stays "low" until y >= 18).
// Run with the launch defaults (anti_xray_caves=false), so only the mask is in play.
// Chunk (64,64) is x/z 1024-1039; probes sit at y 5 (below the mask) unless noted.
const P = {
  near: new Vec3(1031, 5, 1031),     // chunk (64,64): the viewer's chunk
  edge: new Vec3(1057, 5, 1031),     // chunk (66,64): dx=2, in the diamond
  corner: new Vec3(1057, 5, 1047),   // chunk (66,65): dx=2, dz=1, outside it
  far: new Vec3(1105, 5, 1031),      // chunk (69,64)
  late: new Vec3(1032, 6, 1032),     // set while the viewer is above the mask, chunk (64,64)
  surface: new Vec3(1031, 20, 1031), // y >= 16: always real
}
runCheck('L22-YMASK', async bot => {
  const failures = []
  function verdict(name, ok, detail = '') {
    console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` ${detail}` : ''}`)
    if (!ok) failures.push(name)
  }
  async function expectBlock(viewer, name, pos, want, timeout = 10000) {
    let got
    try {
      await waitFor(() => (got = viewer.blockAt(pos)?.name) === want, timeout, name)
      verdict(name, true, `(${got})`)
    } catch { verdict(name, false, `(wanted ${want}, got ${got})`) }
  }
  async function holds(viewer, name, pos, want, ms = 3000) {
    await delay(ms)
    const got = viewer.blockAt(pos)?.name
    verdict(name, got === want, `(${got})`)
  }
  await command(bot, 'gamemode creative @s')
  await command(bot, 'tp @s 1032 80 1032')
  await delay(3000)
  // Probes: distinctive blocks below the mask in several chunks, one at the surface band.
  for (const [k, p] of Object.entries(P)) {
    if (k === 'late') continue
    await command(bot, `setblock ${p.x} ${p.y} ${p.z} minecraft:glowstone`)
  }
  await delay(1500)

  const viewer = await connect(() => {}, 'L22Viewer')
  try {
    await command(bot, 'gamemode spectator L22Viewer')
    await command(bot, 'tp L22Viewer 1032.5 100 1032.5')
    await expectBlock(viewer, 'surface band (y 20) is real', P.surface, 'glowstone')
    await delay(1500)
    for (const k of ['near', 'edge', 'corner', 'far'])
      verdict(`above the mask: ${k} is deepslate`, viewer.blockAt(P[k])?.name === 'deepslate', `(${viewer.blockAt(P[k])?.name})`)
    // A change below the mask must not reach a viewer above it.
    await command(bot, `setblock ${P.late.x} ${P.late.y} ${P.late.z} minecraft:gold_block`)
    await holds(viewer, 'above the mask: a block change below it is not sent', P.late, 'deepslate')

    // Down into the diamond: the near, edge and the late block are real; corner and far are not.
    await command(bot, 'tp L22Viewer 1032.5 10 1032.5')
    await expectBlock(viewer, 'below 16: near revealed', P.near, 'glowstone')
    await expectBlock(viewer, 'below 16: edge of the diamond revealed', P.edge, 'glowstone')
    await expectBlock(viewer, 'below 16: block changed while masked revealed', P.late, 'gold_block')
    verdict('below 16: corner (outside the diamond) stays deepslate', viewer.blockAt(P.corner)?.name === 'deepslate', `(${viewer.blockAt(P.corner)?.name})`)
    verdict('below 16: far stays deepslate', viewer.blockAt(P.far)?.name === 'deepslate', `(${viewer.blockAt(P.far)?.name})`)
    // A change inside the diamond while low is sent.
    await command(bot, `setblock ${P.late.x} ${P.late.y} ${P.late.z} minecraft:emerald_block`)
    await expectBlock(viewer, 'below 16: a change in the diamond is sent', P.late, 'emerald_block')

    // Move to chunk (69,64): far is real now, near has left the diamond and is rock again.
    await command(bot, 'tp L22Viewer 1105.5 10 1032.5')
    await expectBlock(viewer, 'new chunk: far revealed', P.far, 'glowstone')
    await expectBlock(viewer, 'new chunk: near re-hidden', P.near, 'deepslate')
    await expectBlock(viewer, 'new chunk: edge re-hidden', P.edge, 'deepslate')

    // Hysteresis: 17.5 is still low, 19 is not.
    await command(bot, 'tp L22Viewer 1105.5 17.5 1032.5')
    await holds(viewer, 'y 17.5: still low, far still real', P.far, 'glowstone', 2500)
    await command(bot, 'tp L22Viewer 1105.5 19 1032.5')
    await expectBlock(viewer, 'y 19: far re-hidden', P.far, 'deepslate')

    // And back down in the first chunk: revealed again after a re-hide.
    await command(bot, 'tp L22Viewer 1032.5 10 1032.5')
    await expectBlock(viewer, 'down again: near revealed again', P.near, 'glowstone')
    await expectBlock(viewer, 'down again: the changed block is current', P.late, 'emerald_block')
  } finally {
    viewer.end()
    for (const p of Object.values(P)) await command(bot, `setblock ${p.x} ${p.y} ${p.z} minecraft:air`).catch(() => {})
  }
  if (failures.length) throw new Error(failures.join('; '))
}, { timeoutMs: 240000 })
