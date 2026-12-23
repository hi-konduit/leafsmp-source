// Illegal bot: rides a boat and raises it through the air, then moves it 8 blocks in one move. Run with only vehicle = "setback".
const { Vec3 } = require('vec3')
const { runCheck, arena, delay, command, waitFor } = require('../lib')
runCheck('L17-VEHICLE', async bot => {
  await arena(bot)
  await command(bot, 'summon minecraft:oak_boat 1.5 201 1.5')
  const boat = await waitFor(() => Object.values(bot.entities).find(e => e.name === 'oak_boat'), 5000, 'boat did not appear')
  await delay(500)
  bot._client.on('set_passengers', p => console.log('set_passengers', JSON.stringify(p)))
  bot._client.on('attach_entity', p => console.log('attach_entity', JSON.stringify(p)))
  console.log('boat at', boat.position.toString(), 'bot at', bot.entity.position.toString())
  const aim = boat.position.offset(0, 0.3, 0)
  for (const how of ['at', 'plain', 'at']) {
    if (bot.vehicle) break
    await bot.lookAt(aim, true)
    await delay(300)
    if (how === 'at') await bot.activateEntityAt(boat, new Vec3(0, 0.3, 0))
    else await bot.activateEntity(boat)
    await delay(1000)
    console.log('vehicle after activate', how, ':', !!bot.vehicle)
  }
  await waitFor(() => bot.vehicle, 5000, 'bot did not mount the boat')
  await delay(1000)
  bot.physicsEnabled = false
  const back = []
  bot._client.on('vehicle_move', p => back.push({ at: Date.now(), x: p.x, y: p.y, z: p.z }))
  const send = (x, y, z) => bot._client.write('vehicle_move', { x, y, z, yaw: 0, pitch: 0, onGround: false })
  // Boat fly: up and up.
  let since = Date.now()
  for (let i = 1; i <= 30 && !back.some(e => e.at >= since); i++) { send(1.5, 201 + i * 0.3, 1.5); await delay(60) }
  let hit = await waitFor(() => back.find(e => e.at >= since && e.y < 202), 4000, 'boat fly was not set back to where the boat rested')
  console.log('boat fly set back to', hit.x, hit.y, hit.z)
  // Entity speed.
  await delay(1000)
  since = Date.now()
  send(9.5, 201, 1.5)
  hit = await waitFor(() => back.find(e => e.at >= since && Math.abs(e.x - 1.5) < 1), 4000, 'boat speed was not set back')
  console.log('PASS boat fly and boat speed were set back; last to', hit.x, hit.y, hit.z)
}, { timeoutMs: 90000 })
