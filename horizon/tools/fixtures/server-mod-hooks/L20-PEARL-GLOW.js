const { connect, runCheck, command, waitFor, delay } = require('../lib')

// Leaf pearl ESP (horizon-pearl-glow, default true): a pearl thrown on the far side of an opaque wall is
// sent to the viewer and carries the glowing flag (entity flags bit 0x40). A zombie in the same place
// stays hidden, so the wall really culls.
runCheck('L20-PEARL-GLOW', async bot => {
  const messages = []
  bot.on('messagestr', text => messages.push(text))
  const failures = []
  async function expect(name, fn, timeout = 8000) {
    try { await waitFor(fn, timeout, name); console.log(`PASS ${name}`) }
    catch { failures.push(name); console.log(`FAIL ${name}`) }
  }
  await command(bot, 'gamemode creative @s')
  await command(bot, 'time set midnight')
  await command(bot, 'gamerule spawn_mobs false')
  await command(bot, 'kill @e[tag=l20pearl]')
  await command(bot, 'tp @s 60.5 206 65.5')
  await delay(1500)
  await command(bot, 'fill 50 200 55 70 200 100 stone')
  await command(bot, 'fill 60 201 54 60 205 76 stone')
  await command(bot, 'fill 61 201 54 70 205 76 air')
  const viewer = await connect(() => {}, 'L20Pearl')
  const named = (name) => Object.values(viewer.entities).find(e => e.name === name && e.position?.x > 62 && e.position?.x < 66)
  try {
    await command(bot, 'tp L20Pearl 56.5 201 65.5')
    await waitFor(() => viewer.blockAt(viewer.entity.position.offset(4, 0, 0))?.name === 'stone', 15000, 'viewer received the wall')
    await delay(1200)
    // A real throw: the viewer must see the pearl in flight with the glowing flag.
    await command(bot, 'tp @s 62.5 201 65.5')
    await delay(800)
    await command(bot, 'give @s minecraft:ender_pearl 4')
    await waitFor(() => bot.inventory.items().some(i => i.name === 'ender_pearl'), 5000, 'pearl given')
    await bot.equip(bot.inventory.items().find(i => i.name === 'ender_pearl'), 'hand')
    await bot.look(-Math.PI / 2, 0.5, true)
    const sawGlow = []
    const poll = setInterval(() => {
      const p = Object.values(viewer.entities).find(e => e.name === 'ender_pearl')
      if (p) sawGlow.push(typeof p.metadata?.[0] === 'number' && (p.metadata[0] & 0x40) !== 0)
    }, 50)
    bot.activateItem()
    await delay(2500)
    clearInterval(poll)
    console.log(`thrown pearl seen in ${sawGlow.length} samples, glowing in ${sawGlow.filter(Boolean).length}`)
    await expect('a thrown pearl is seen by another player', () => sawGlow.length > 0, 100)
    await expect('a thrown pearl glows for the other player', () => sawGlow.some(Boolean), 100)
    await command(bot, 'kill @e[type=minecraft:ender_pearl]')
    await command(bot, 'tp @s 60.5 206 65.5')
    await command(bot, 'summon minecraft:zombie 64.5 201 65.5 {NoAI:1b,PersistenceRequired:1b,Tags:["l20pearl"]}')
    await delay(2500)
    console.log('entities seen: ' + JSON.stringify(Object.values(viewer.entities).map(e => [e.name, e.position?.x, e.position?.y, e.position?.z, e.metadata?.[0]])))
    if (named('zombie')) { failures.push('zombie behind the wall is hidden (control)'); console.log('FAIL zombie behind the wall is hidden (control)') }
    else console.log('PASS zombie behind the wall is hidden (control)')
  } finally {
    viewer.end()
    await command(bot, 'kill @e[tag=l20pearl]')
    await command(bot, 'gamerule spawn_mobs true')
  }
  if (failures.length) throw new Error(failures.join('; '))
})
