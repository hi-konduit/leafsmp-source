const { connect, runCheck, command, waitFor, delay, Vec3 } = require('../lib')

// More candidate entities than one viewer's per-tick ray budget (96): the ones
// beyond the budget (the farthest) must still be decided. Three zombies stand
// behind a wall, farther than a 120-zombie crowd in the viewer's open room.
runCheck('L15-CROWD-CULL', async bot => {
  const failures = []
  async function expect(name, fn, timeout = 10000) {
    try { await waitFor(fn, timeout, name); console.log(`PASS ${name}`) }
    catch { failures.push(name); console.log(`FAIL ${name}`) }
  }
  await command(bot, 'gamemode creative @s')
  await command(bot, 'time set midnight')
  await command(bot, 'gamerule spawn_mobs false')
  await command(bot, 'kill @e[tag=l15crowd]')
  await command(bot, 'tp @s 1100.5 206 1100.5')
  await delay(2500)
  await command(bot, 'fill 1090 200 1090 1130 200 1112 minecraft:stone')
  await command(bot, 'fill 1090 201 1090 1109 206 1112 minecraft:air')
  await command(bot, 'fill 1110 201 1090 1110 206 1112 minecraft:stone')
  await command(bot, 'fill 1111 201 1090 1130 206 1112 minecraft:air')
  const viewer = await connect(() => {}, 'L15Crowd')
  const zombies = (lo, hi) => Object.values(viewer.entities).filter(e => e.name === 'zombie' && e.position?.x > lo && e.position?.x < hi)
  try {
    await command(bot, 'tp L15Crowd 1100.5 201 1100.5')
    await waitFor(() => viewer.blockAt(new Vec3(1110, 202, 1100))?.name === 'stone', 15000, 'viewer received the wall')
    await delay(1200)
    for (let x = 1101; x <= 1108; x++) for (let z = 1095; z <= 1109; z++) {
      await command(bot, `summon minecraft:zombie ${x}.5 201 ${z}.5 {NoAI:1b,PersistenceRequired:1b,Tags:["l15crowd"]}`)
    }
    for (const z of [1096, 1100, 1104]) {
      await command(bot, `summon minecraft:zombie 1118.5 201 ${z}.5 {NoAI:1b,PersistenceRequired:1b,Tags:["l15crowd"]}`)
    }
    await expect('120 zombies in the open room are sent', () => zombies(1100, 1110).length >= 115, 20000)
    await delay(3000)
    const behind = zombies(1110, 1130).length
    console.log(`open-room zombies ${zombies(1100, 1110).length}, behind the wall ${behind}`)
    if (behind !== 0) { failures.push(`${behind} zombies behind the wall are sent`); console.log(`FAIL ${behind} zombies behind the wall are sent`) }
    else console.log('PASS zombies behind the wall are not sent although the crowd exceeds the ray budget')
    // The viewer jumps to the far side: every cached decision is invalidated at
    // once and 123 entities need a new one, more than one tick's ray budget.
    await command(bot, 'tp L15Crowd 1118.5 201 1100.5')
    await expect('the crowd behind the wall is withheld after a viewer jump', () => zombies(1100, 1110).length === 0, 10000)
    console.log(`after jump: crowd side ${zombies(1100, 1110).length}, wall side ${zombies(1110, 1130).length}`)
    await expect('the three zombies on the viewer side are sent', () => zombies(1110, 1130).length === 3, 10000)
    // And back: the crowd must reappear, nothing left stale-hidden.
    await command(bot, 'tp L15Crowd 1100.5 201 1100.5')
    await expect('the crowd reappears when the viewer returns', () => zombies(1100, 1110).length >= 115, 10000)
    await delay(1500)
    if (zombies(1110, 1130).length !== 0) { failures.push('zombies behind the wall are withheld again'); console.log('FAIL zombies behind the wall are withheld again') }
    else console.log('PASS zombies behind the wall are withheld again')
  } finally {
    viewer.end()
    await command(bot, 'kill @e[tag=l15crowd]')
    await command(bot, 'gamerule spawn_mobs true')
  }
  if (failures.length) throw new Error(failures.join('; '))
}, { timeoutMs: 300000 })
