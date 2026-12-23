const { connect, runCheck, command, waitFor, delay } = require('../lib')

// Pearl-glitch exception (L14/L15): a viewer whose eye is inside the only wall
// between it and a zombie still receives the zombie (only the block holding the
// eye is passed over). The viewer is placed in the wall with /tp as a stand-in
// for the pearl glitch; a real pearl corner is not scripted.
runCheck('L15-PEARL-EYE', async bot => {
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
  await command(bot, 'kill @e[tag=l15eye]')
  await command(bot, 'tp @s 60.5 206 65.5')
  await delay(1500)
  await command(bot, 'fill 50 200 55 70 200 100 stone')
  await command(bot, 'fill 60 201 54 60 205 76 stone')
  await command(bot, 'fill 61 201 54 70 205 76 air')
  const viewer = await connect(() => {}, 'L15Eye')
  const zombie = () => Object.values(viewer.entities).find(e => e.name === 'zombie' && e.position?.x > 62 && e.position?.x < 66)
  try {
    await command(bot, 'tp L15Eye 56.5 201 65.5')
    await waitFor(() => viewer.blockAt(viewer.entity.position.offset(4, 0, 0))?.name === 'stone', 15000, 'viewer received the wall')
    await delay(1200)
    await command(bot, 'summon minecraft:zombie 64.5 201 65.5 {NoAI:1b,PersistenceRequired:1b,Tags:["l15eye"]}')
    await command(bot, 'execute if entity @e[type=minecraft:zombie,tag=l15eye,x=64,y=201,z=65,distance=..3] run say L15-EYE-SERVER-ZOMBIE')
    await expect('server has the zombie', () => messages.some(m => m.includes('L15-EYE-SERVER-ZOMBIE')))
    await delay(2500)
    console.log('entities seen: ' + JSON.stringify(Object.values(viewer.entities).map(e => [e.name, e.position?.x, e.position?.y, e.position?.z])))
    console.log('viewer eye ' + JSON.stringify(viewer.entity.position))
    if (zombie()) { failures.push('zombie behind the wall is hidden from the open side'); console.log('FAIL zombie behind the wall is hidden from the open side') }
    else console.log('PASS zombie behind the wall is hidden from the open side')
    // Eye (y + 1.62) lands in the wall block (60, 202, 65).
    await command(bot, 'tp L15Eye 60.5 201 65.5')
    await delay(600)
    const p = viewer.entity.position
    console.log(`viewer at ${p.x.toFixed(2)} ${p.y.toFixed(2)} ${p.z.toFixed(2)}`)
    await command(bot, 'execute if entity @e[name=L15Eye,x=60,y=201,z=65,dx=0.99,dy=1,dz=0.99] run say L15-EYE-IN-WALL')
    await expect('server places the viewer inside the wall block', () => messages.some(m => m.includes('L15-EYE-IN-WALL')))
    await expect('zombie is sent to a viewer whose eye is in the wall', zombie)
  } finally {
    viewer.end()
    await command(bot, 'kill @e[tag=l15eye]')
    await command(bot, 'gamerule spawn_mobs true')
  }
  if (failures.length) throw new Error(failures.join('; '))
})
