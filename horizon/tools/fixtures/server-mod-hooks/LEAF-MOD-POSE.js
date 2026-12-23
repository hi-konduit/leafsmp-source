const { runCheck, arena, command, waitFor, delay, look } = require('../lib')
runCheck('LEAF-MOD-POSE', async bot => {
  const messages = []
  bot.on('messagestr', s => messages.push(s))
  async function query(cmd, tag) {
    messages.length = 0
    await command(bot, cmd)
    await waitFor(() => messages.some(s => s.includes(tag)), 4000, `${cmd} reply`)
    return messages.find(s => s.includes(tag))
  }
  async function pose() {
    const line = await query('pose', 'pose self')
    const m = line.match(/yaw=(-?[\d.]+) pitch=(-?[\d.]+) ground=(true|false)/)
    if (!m) throw new Error(`no pose: ${line}`)
    return { yaw: Number(m[1]), pitch: Number(m[2]), ground: m[3] === 'true' }
  }
  await arena(bot)
  await look(bot, 0, 0)
  await delay(300)
  const a = await pose()
  await look(bot, Math.PI / 2, 0)
  await delay(300)
  const b = await pose()
  // Yaw wraps at 360 degrees, so compare the signed turn normalised to (-180, 180].
  const turn = ((b.yaw - a.yaw + 540) % 360) - 180
  if (Math.abs(Math.abs(turn) - 90) > 4) throw new Error(`yaw did not turn 90 degrees: ${a.yaw} -> ${b.yaw}`)
  console.log('PASS the reported yaw follows the look direction')
  await look(bot, Math.PI / 2, 0.5)
  await delay(300)
  const c = await pose()
  if (Math.abs(Math.abs(c.pitch - b.pitch) - 28.65) > 4) throw new Error(`pitch did not tilt 28.6 degrees: ${b.pitch} -> ${c.pitch}`)
  console.log('PASS the reported pitch follows the look direction')
  const standing = await pose()
  if (!standing.ground) throw new Error(`standing on the floor reads on-ground=false`)
  console.log('PASS a player on the floor reads on-ground')
  await command(bot, 'tp @s 0.5 230 0.5')
  await delay(200)
  const flying = await pose()
  if (flying.ground) throw new Error('a player in the air reads on-ground=true')
  console.log('PASS a player in the air does not read on-ground')
  await arena(bot)
  await command(bot, 'level weather false false 0')
  await delay(300)
  const clear = await query('wx', 'wx raining=')
  if (!clear.includes('wx raining=false')) throw new Error(`clear weather reads: ${clear}`)
  console.log('PASS clear weather reads as not raining')
  await command(bot, 'level weather true false 600')
  await delay(300)
  const rain = await query('wx', 'wx raining=')
  if (!rain.includes('wx raining=true')) throw new Error(`rain reads: ${rain}`)
  console.log('PASS rain reads as raining')
  await command(bot, 'level weather false false 0')
})
