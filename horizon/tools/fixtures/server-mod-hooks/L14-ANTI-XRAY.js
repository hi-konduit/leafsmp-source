const { connect, runCheck, command, waitFor, delay, Vec3 } = require('../lib')

// Anti-xray (L14): a joined player is sent stone where a walled-in diamond
// is, and the real diamond once a block beside it is mined. The server still
// knows the real block: destroying the ore drops a diamond.
runCheck('L14-ANTI-XRAY', async bot => {
  const failures = []
  async function expect(name, condition) {
    try { await waitFor(condition, 8000, name); console.log(`PASS ${name}`) }
    catch { failures.push(name); console.log(`FAIL ${name}`) }
  }
  const messages = []
  bot.on('messagestr', text => messages.push(text))
  const ore = new Vec3(40, 183, 40)
  const tunnelBlock = new Vec3(41, 183, 40)

  await command(bot, 'gamemode creative @s')
  // A stone cube with the diamond at its centre; an air tunnel from the east
  // reaches the stone beside the diamond, so mining that stone exposes it.
  // Right after a server start the chunk may not be loaded yet ("That position is
  // not loaded"): the old cube, with its ore exposed, would stay and be sent as it is.
  for (let attempt = 0; attempt < 20; attempt++) {
    const from = messages.length
    await command(bot, 'fill 37 180 37 43 186 43 stone')
    await command(bot, 'fill 42 183 40 43 184 40 air')
    await delay(300)
    if (!messages.slice(from).some(m => m.includes('not loaded'))) break
    await delay(1000)
  }
  await command(bot, 'setblock 40 183 40 minecraft:diamond_ore')
  await delay(500)

  // The observer stands above the cube and sees its chunk data.
  const observer = await connect(() => {}, 'L14Observer')
  try {
    await command(bot, 'tp L14Observer 40.5 195 40.5')
    await expect('observer has the chunk', () => observer.blockAt(ore) !== null)
    await expect('walled-in ore is sent as stone', () => observer.blockAt(ore)?.name === 'stone')
    console.log(`DETAIL ore=${observer.blockAt(ore)?.name} cube=${observer.blockAt(new Vec3(38, 183, 40))?.name} tunnel=${observer.blockAt(new Vec3(42, 183, 40))?.name} dim=${observer.game.dimension} y=${observer.entity.position.y}`)

    // Mine the stone beside the ore from the tunnel: the observer gets the real block.
    await command(bot, 'tp @s 42.5 183 40.5')
    await delay(500)
    await bot.dig(bot.blockAt(tunnelBlock), true)
    await expect('exposed ore is revealed to the observer', () => observer.blockAt(ore)?.name === 'diamond_ore')

    // The server destroys the real block: a diamond drops (the mined block was never a stone).
    await command(bot, `setblock ${ore.x} ${ore.y} ${ore.z} minecraft:air destroy`)
    await command(bot, 'execute if entity @e[type=item,distance=..4,nbt={Item:{id:"minecraft:diamond"}}] run say L14-DROP-FOUND')
    await expect('the real ore drops a diamond', () => messages.some(m => m.includes('L14-DROP-FOUND')))

    // The extended sticky piston pulls the stone off the ore on retraction.
    await command(bot, 'setblock 41 183 40 minecraft:stone')
    await command(bot, 'setblock 42 183 40 minecraft:air')
    await command(bot, 'setblock 43 183 40 minecraft:sticky_piston[facing=west]')
    await command(bot, 'setblock 43 184 40 minecraft:redstone_block')
    await expect('sticky piston extends', () => observer.blockAt(new Vec3(42, 183, 40))?.name === 'piston_head')
    console.log(`DETAIL piston=${observer.blockAt(new Vec3(43, 183, 40))?.name} head=${observer.blockAt(new Vec3(42, 183, 40))?.name} server=${bot.blockAt(new Vec3(42, 183, 40))?.name}`)
    await command(bot, 'setblock 40 183 40 minecraft:diamond_ore')
    await expect('piston test ore is masked', () => observer.blockAt(ore)?.name === 'stone')
    await command(bot, 'setblock 43 184 40 minecraft:air')
    await expect('piston retraction reveals the ore', () => observer.blockAt(ore)?.name === 'diamond_ore')
  } finally {
    observer.end()
  }
  if (failures.length) throw new Error(failures.join('; '))
})
