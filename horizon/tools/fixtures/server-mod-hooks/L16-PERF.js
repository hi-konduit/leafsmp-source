const { connect, runCheck, command, waitFor, delay } = require('../lib')
const fs = require('node:fs')
const path = require('node:path')
const { layout } = require('../slot')

// Cave hiding cost (L16): N viewers on natural terrain (real caves underneath) join, then walk
// for 20 s. Reports bytes received per viewer (join window, walking window) and marks the log
// offsets so the server's tick spans (lan_caves, lan_chunks) can be read for the window.
// PERF_BOTS = total viewers including the host bot (1, 5, 20).
runCheck('L16-PERF', async bot => {
  const total = Math.max(1, Number(process.env.PERF_BOTS || 5))
  await command(bot, 'gamemode creative @s')
  await command(bot, 'gamerule spawn_mobs false')
  await delay(1500)
  const counters = []
  const count = (b, i) => {
    counters[i] = { join: 0, walk: 0, phase: 'join' }
    b._client.on('packet', (data, meta, buffer, full) => { counters[i][counters[i].phase] += (full || buffer || Buffer.alloc(0)).length })
  }
  count(bot, 0)
  const bots = [bot]
  const log = path.join(layout().dir, 'logs', 'latest.log')
  console.log(`PERF_JOIN_START ${Date.now()} offset=${fs.statSync(log).size}`)
  try {
    for (let i = 1; i < total; i++) {
      const b = await connect(b => count(b, i), `L16Perf${i}`)
      bots.push(b)
      await command(bot, `gamemode creative L16Perf${i}`)
      const a = (i / total) * Math.PI * 2
      await command(bot, `execute at @s run tp L16Perf${i} ~${Math.round(Math.cos(a) * 40)} ~2 ~${Math.round(Math.sin(a) * 40)}`)
    }
    if (bots.some(b => b.harnessFailure || !b.entity)) throw Error('not all bots are connected')
    await delay(8000)
    console.log(`PASS ${total} viewers connected`)
    bots.forEach((b, i) => { counters[i].phase = 'walk'; b.setControlState('forward', true); b.setControlState('sprint', true) })
    console.log(`PERF_STEADY_START ${Date.now()} offset=${fs.statSync(log).size}`)
    for (let t = 0; t < 10; t++) {
      await delay(2000)
      bots.forEach((b, i) => { if (i > 0 || t % 3 === 0) b.look(((t * 1.3 + i) % 6.28), 0, true) })
    }
    console.log(`PERF_STEADY_END ${Date.now()} offset=${fs.statSync(log).size}`)
    bots.forEach(b => { b.setControlState('forward', false); b.setControlState('sprint', false) })
    if (bots.some(b => b.harnessFailure)) throw Error('a viewer disconnected during the walk')
    const sum = k => counters.reduce((n, c) => n + c[k], 0)
    console.log(`PERF_BYTES viewers=${total} join_total=${sum('join')} join_per=${Math.round(sum('join') / total)} walk_total=${sum('walk')} walk_per=${Math.round(sum('walk') / total)}`)
  } finally {
    for (const b of bots.slice(1)) b.end()
    await command(bot, 'gamerule spawn_mobs true')
  }
}, { timeoutMs: 400000 })
