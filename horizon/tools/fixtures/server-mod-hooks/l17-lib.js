// Helpers for the L17 movement bots: what the server did to the bot, seen from the bot.
const { delay, waitFor } = require('../lib')

// Every position packet the server sends (a teleport: a setback is one).
function watchSetbacks(bot) {
  const events = []
  bot._client.on('position', p => events.push({ at: Date.now(), x: p.x, y: p.y, z: p.z }))
  return events
}
async function expectSetback(events, since, test, why, ms = 5000) {
  return waitFor(() => events.find(e => e.at >= since && test(e)), ms, why)
}
async function expectNoSetback(events, since, ms, why) {
  await delay(ms)
  const hit = events.find(e => e.at >= since)
  if (hit) throw new Error(`${why}: server teleported the bot to ${hit.x.toFixed(2)},${hit.y.toFixed(2)},${hit.z.toFixed(2)}`)
}
const flags = onGround => ({ onGround, hasHorizontalCollision: false })
const move = (bot, x, y, z, onGround) => bot._client.write('position', { x, y, z, flags: flags(onGround) })
module.exports = { watchSetbacks, expectSetback, expectNoSetback, move, flags }
