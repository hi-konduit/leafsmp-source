const { connect, runCheck, command, waitFor, delay } = require('../lib')

// Anti-ESP (L14): a sneaking player behind a wall is not sent to a viewer
// on the other side (vanilla gives no name-tag hint through the wall); a
// standing one is (vanilla shows its name tag through the wall); and one
// that sneaks into the open is sent as soon as a ray reaches it.
runCheck('L14-ANTI-ESP', async bot => {
  const failures = []
  async function expect(name, condition) {
    try { await waitFor(condition, 6000, name); console.log(`PASS ${name}`) }
    catch { failures.push(name); console.log(`FAIL ${name}`) }
  }
  async function absent(name, condition) {
    await delay(2500)
    if (condition()) { failures.push(name); console.log(`FAIL ${name}`) } else console.log(`PASS ${name}`)
  }
  await command(bot, 'gamemode creative @s')
  // A stone floor at y=200 with a wall across it at x=60 (z 54..76, up to y=205).
  // The viewer stands at x=56 and the target at x=64, both on the floor.
  await command(bot, 'tp @s 60.5 206 65.5')
  await command(bot, 'fill 50 200 55 70 200 100 stone')
  await command(bot, 'fill 60 201 54 60 205 76 stone')
  const viewer = await connect(() => {}, 'L14Viewer')
  const target = await connect(() => {}, 'L14Target')
  const seen = () => Object.values(viewer.entities).some(e => e.type === 'player' && e.username === 'L14Target')
  try {
    await command(bot, 'tp L14Viewer 56.5 201 65.5')
    await command(bot, 'tp L14Target 64.5 201 65.5')
    await delay(1000)
    target.setControlState('sneak', true)
    await delay(500)

    await absent('a sneaking player behind a wall is not sent', seen)
    if (!Object.keys(viewer.players).includes('L14Target')) failures.push('hidden player leaves the tab list')
    await target.setControlState('sneak', false)
    await delay(1000)
    await expect('a standing player behind a wall is sent (vanilla shows its name tag)', seen)

    target.setControlState('sneak', true)
    await absent('sneaking again hides it again', seen)

    await target.lookAt(target.entity.position.offset(0, 0, 30), true)
    target.setControlState('forward', true)
    try {
      await waitFor(() => target.entity.position.z > 83, 30000, 'target walks beyond the wall')
      await expect('a sneaking player walking into the open is sent', seen)
    } finally { target.setControlState('forward', false) }
  } finally {
    viewer.end()
    target.end()
  }
  if (failures.length) throw new Error(failures.join('; '))
})
