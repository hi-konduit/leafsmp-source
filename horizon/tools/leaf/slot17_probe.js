// Probe the blocks around the slot 17 vault / table positions (read-only). Copied into the harness bot/checks by hand.
const { runCheck, arena, command, delay, waitFor } = require('../lib')
const fs = require('node:fs')
const L = JSON.parse(process.env.PROBE_JSON)
runCheck('SLOT17-PROBE', async bot => {
  const op = c => command(bot, c)
  await arena(bot)
  for (const [name, dim, [x, y, z]] of L) {
    await op(`execute in ${dim} run forceload add ${x} ${z}`)
    await delay(1500)
    await op(`execute in ${dim} run tp @s ${x + 0.5} ${y + 3} ${z + 0.5}`)
    await delay(3500)
    const V = bot.entity.position.constructor
    const at = (dx, dy, dz) => { const b = bot.blockAt(new V(x + dx, y + dy, z + dz)); return b ? b.name : '?' }
    const col = [-2, -1, 0, 1, 2].map(dy => at(0, dy, 0)).join(',')
    let row = ''
    for (const dz of [-2, -1, 0, 1, 2]) row += '  ' + [-2, -1, 0, 1, 2].map(dx => at(dx, 0, dz)[0] === 'a' ? '.' : at(dx, 0, dz)[0]).join('') + '\n'
    console.log(`${name} ${dim} ${x},${y},${z}: column y-2..y+2 = ${col}\n${row}`)
  }
}, { timeoutMs: 300000 })
