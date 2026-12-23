const { runCheck, command, waitFor, delay, Vec3 } = require('../lib')

// Leaf tripwire dupe (horizon-tripwire-dupe, default true): the pre-1.21.2 string dupe, MC-59471.
// Six strings sit between two tripwire hooks and water enters at the east end, so it flows west along
// the line. The first string breaks and the hook is told; five ticks later the next string breaks, and
// the hook, whose own 10-tick recalculation has not run yet, writes its cached copy of that just-broken
// string back. The water breaks it again: 6 strings broke and 7 dropped (the number in the bug report).
// Hoppers under the strings count the drops. With the dupe off exactly 6 drop, like current vanilla
// (L20_TRIPWIRE_EXPECT=off, with `horizon-tripwire-dupe = false` under server.toml [properties]).
runCheck('L20-TRIPWIRE-DUPE', async bot => {
  const expectDupe = (process.env.L20_TRIPWIRE_EXPECT ?? 'dupe') === 'dupe'
  const lines = []
  bot.on('messagestr', s => lines.push(s))
  await command(bot, 'gamemode creative @s')
  await command(bot, 'time set noon')
  await command(bot, 'tp @s 4.5 201 6.5')
  await delay(800)
  const Y = 201, Z = -4
  const layout = process.env.L20_TRIPWIRE_LAYOUT ?? 'end'
  const cells = [-3, -2, -1, 0, 1, 2]
  const fill = (a, b, block) => command(bot, `fill ${a} ${b} ${block}`)
  await fill(`-6 ${Y - 1} -7`, `6 ${Y + 4} 4`, 'minecraft:air')
  await fill(`-6 ${Y - 1} -7`, `6 ${Y - 1} 4`, 'minecraft:stone')
  await command(bot, `setblock -5 ${Y} ${Z} minecraft:stone`)
  await command(bot, `setblock 4 ${Y} ${Z} minecraft:stone`)
  for (const x of cells) await command(bot, `setblock ${x} ${Y - 1} ${Z} minecraft:hopper`)
  await command(bot, `setblock -4 ${Y} ${Z} minecraft:tripwire_hook[facing=east]`)
  for (const x of cells) await command(bot, `setblock ${x} ${Y} ${Z} minecraft:tripwire`)
  await command(bot, `setblock 3 ${Y} ${Z} minecraft:tripwire_hook[facing=west]`)
  await delay(1200)
  const block = (x, y, z) => bot.blockAt(new Vec3(x, y, z))?.name ?? 'unknown'
  const show = tag => console.log(`${tag}: ${[-4, ...cells, 3].map(x => block(x, Y, Z).replace('tripwire_hook', 'H').replace('tripwire', 'S').replace('water', 'w')).join(' ')}`)
  show('machine built')
  const props = x => { const b = bot.blockAt(new Vec3(x, Y, Z)); return b ? JSON.stringify(b.getProperties()) : 'none' }
  console.log(`hook A ${props(-4)} string ${props(-3)} hook B ${props(3)}`)
  async function strings() {
    let n = 0, hooks = 0
    for (const x of cells) {
      const from = lines.length
      await command(bot, `data get block ${x} ${Y - 1} ${Z} Items`)
      await waitFor(() => lines.slice(from).some(s => /block data|has no|Found no/.test(s)), 4000, 'hopper data reply')
      const reply = lines.slice(from).find(s => /block data|has no|Found no/.test(s))
      for (const m of reply.matchAll(/count: (\d+), Slot: \d+b, id: "minecraft:string"/g)) n += Number(m[1])
      for (const m of reply.matchAll(/count: (\d+), Slot: \d+b, id: "minecraft:tripwire_hook"/g)) hooks += Number(m[1])
    }
    return { n, hooks }
  }
  const before = await strings()
  if (before.n !== 0) throw new Error('hoppers not empty before the test')
  if (layout === 'mid') await command(bot, `setblock -1 ${Y + 1} ${Z} minecraft:water`)
  else if (layout === 'side') await command(bot, `setblock -3 ${Y} ${Z + 1} minecraft:water`)
  else if (layout === 'end') await command(bot, `setblock 2 ${Y} ${Z + 1} minecraft:water`)
  let last = ''
  const t0 = Date.now()
  const watch = setInterval(() => {
    const row = [-4, ...cells, 3].map(x => block(x, Y, Z).replace('tripwire_hook', 'H').replace('tripwire', 'S').replace('water', 'w').replace('air', '.')).join(' ')
    if (row !== last) { last = row; console.log(`  +${Date.now() - t0}ms ${row}`) }
  }, 40)
  const samples = []
  for (let t = 0; t < 6; t++) {
    await delay(2000)
    const s = await strings()
    samples.push(s.n)
    show(`t=${(t + 1) * 2}s strings=${s.n} hooks=${s.hooks}`)
  }
  clearInterval(watch)
  console.log(`[${layout}] strings dropped from 6 broken: ${JSON.stringify(samples)}`)
  const total = samples[samples.length - 1]
  if (expectDupe) {
    if (total <= 6) throw new Error(`no dupe: ${total} string(s) from 6 broken`)
    console.log(`PASS water along six strings between two hooks dropped ${total} strings (more than the 6 that broke)`)
  } else {
    if (total > 6) throw new Error(`dupe with tripwire_dupe=false: ${total} strings from 6`)
    console.log(`PASS with the dupe off the six strings dropped ${total}, like current vanilla`)
  }
  await command(bot, `fill -6 ${Y - 1} -7 6 ${Y + 4} 4 minecraft:air`)
})
