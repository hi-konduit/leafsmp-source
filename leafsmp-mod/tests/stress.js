// Leaf SMP v2 live 2-bot stress test: Lifesteal, /withdraw floor, Spawn Guy, shrine, season powers, 1-of-1 Mace,
// 0-heart ghost-out and /revive. Needs ~/leaf-test-v2 running on 25570 and ViaProxy 127.0.0.1:35727 -> 25570.
// Players: StressAlpha (A), StressBeta (B) are plain survival players; HarnessBot is the op who sets the stage.
// Usage: npm i && node stress.js
const { connect, ask, cmd, delay, waitFor, rightClick } = require('./lib')
const results = []
const swap = bot => bot._client.write('block_dig', { status: 6, location: { x: 0, y: 0, z: 0 }, face: 0, sequence: 0 })
const SPAWN = { x: -15.5, z: -39.5 }
let A, B, ADM
const note = (...a) => console.log('   ', ...a)
function assert(c, m) { if (!c) throw new Error(m) }
async function scenario(name, fn) {
  try { const d = await fn(); results.push([name, 'PASS', d || '']); console.log('PASS', name, d || '') }
  catch (e) { results.push([name, 'FAIL', e.message]); console.log('FAIL', name, '-', e.message) }
}
async function hearts(bot) {
  const l = await ask(bot, 'leaf status', 900)
  const m = l.join(' ').match(/Hearts: (\d+)\/20/)
  if (m) return Number(m[1])
  if (l.join(' ').includes('out of hearts')) return 0
  throw new Error('no status: ' + l.join(' | '))
}
const season = async bot => (await ask(bot, 'leaf status', 900)).join(' ').match(/Season: (\w+)/)?.[1]
const count = (bot, name) => bot.inventory.items().filter(i => i.name === name).reduce((n, i) => n + i.count, 0)
async function waitHealthy(bot) { await waitFor(() => bot.health > 0 && bot.entity, 15000, 'alive'); await delay(500) }
// Move a player to a spot on the arena, via the op.
async function place(bot, x, z = 0.5) { await cmd(ADM, `tp ${bot.username} ${x} 201 ${z}`); await delay(900) }
async function hit(att, vic, swings = 25) {
  const sword = att.inventory.items().find(i => i.name === 'diamond_sword')
  if (sword) await att.equip(sword, 'hand')
  let died = false; vic.once('death', () => { died = true })
  for (let i = 0; i < swings && !died; i++) {
    const e = att.nearestEntity(en => en.type === 'player' && en.username === vic.username)
    if (!e) throw new Error('victim entity not visible to attacker')
    await att.lookAt(e.position.offset(0, 1, 0), true); await delay(300)   // the look packet must reach the anticheat first
    att.attack(e)
    await delay(750)
  }
  return died
}
async function eat(bot, n) {
  for (let i = 0; i < n; i++) {
    const it = bot.inventory.items().find(x => x.name === 'golden_apple'); assert(it, 'no heart item to eat')
    await bot.equip(it, 'hand'); const before = count(bot, 'golden_apple')
    bot.activateItem(); await delay(2000); bot.deactivateItem()
    await waitFor(() => count(bot, 'golden_apple') < before, 4000, 'heart not consumed')
  }
}

;(async () => {
  A = await connect('StressAlpha'); B = await connect('StressBeta'); ADM = await connect('HarnessBot')
  const alphaJoin = A.lines.join(' | '), betaJoin = B.lines.join(' | ')
  await cmd(ADM, 'gamemode creative @s')
  await cmd(ADM, 'execute in minecraft:overworld run tp @s 0.5 202 0.5')
  await delay(3000)
  await cmd(ADM, 'fill -8 198 -8 8 210 8 minecraft:air'); await cmd(ADM, 'fill -8 200 -8 8 200 8 minecraft:stone')
  for (const b of [A, B]) { await place(b, b === A ? 0.5 : 2.5); await cmd(ADM, `gamemode survival ${b.username}`) }
  await delay(2500)
  const kr = (await ask(ADM, 'gamerule keep_inventory')).join(' ')
  const keepWas = /true/.test(kr)
  await cmd(ADM, 'gamerule keep_inventory true')
  await cmd(ADM, `give StressAlpha minecraft:diamond_sword`); await cmd(ADM, `give StressBeta minecraft:diamond_sword`)
  await delay(800)

  await scenario('01 fresh bots: 10/20 hearts, Season, 30m grace', async () => {
    for (const [n, j] of [['A', alphaJoin], ['B', betaJoin]]) {
      assert(/(29:[3-5]\d|30:00) of starter grace/.test(j), `${n}: no 30:00 grace in join text: ${j}`)
      assert(/you're (Spring|Summer|Fall|Winter|Autumn) with 10 hearts/.test(j), `${n}: no season/10 hearts: ${j}`)
    }
    assert(await hearts(A) === 10 && await hearts(B) === 10, 'status not 10/20')
    return `A=${await season(A)} B=${await season(B)}`
  })

  await scenario('02 newbie protection blocks PvP', async () => {
    const hp = B.health; const bar = []
    const onBar = (d, meta) => { if (['action_bar', 'system_chat', 'chat'].includes(meta.name)) bar.push(JSON.stringify(d)) }; A._client.on('packet', onBar)
    let died, msg
    try {
      died = await hit(A, B, 5)
      assert(!died && B.health >= hp - 0.01, `Beta hurt while protected: ${hp} -> ${B.health}`)
      msg = bar.find(s => /protect|grace/i.test(s)); if (msg) msg = msg.slice(0, 140); else note('no protection notice seen (blocked hits are silent for the client?)')
    } finally {
      A._client.removeListener('packet', onBar)
      note((await ask(ADM, 'leaf protect StressBeta off')).join(' ')); await ask(ADM, 'leaf protect StressAlpha off')
    }
    return msg
  })

  await scenario('03 real PvP kill: B loses 1 (9/20), A takes the Heart and eats it (11/20)', async () => {
    const died = await hit(A, B, 30); assert(died, 'Beta never died to Alpha')
    await waitHealthy(B); await delay(1000)
    const b = await hearts(B), a0 = await hearts(A), item = count(A, 'golden_apple')
    assert(b === 9, `Beta expected 9, got ${b}`)
    assert(item === 1, `Alpha got ${item} Heart items (needs alt_min_playtime_minutes = 0 in the test config)`)
    await eat(A, 1); const a = await hearts(A)
    assert(a === 11, `Alpha expected 11 after eating, got ${a} (was ${a0})`)
    return `A ${a0} -> ${a} after eating the stolen Heart, B=${b}`
  })

  await place(B, 2.5)
  await scenario('04 /withdraw to 1 heart, floor refuses 2nd', async () => {
    const n0 = B.lines.length
    await cmd(B, 'withdraw 8'); await delay(800)
    assert(await hearts(B) === 1, 'Beta not at 1 heart')
    assert(count(B, 'golden_apple') === 8, `heart items: ${count(B, 'golden_apple')}`)
    const r = await ask(B, 'withdraw 1'); assert(/keep at least 1/i.test(r.join(' ')), 'floor not refused: ' + r.join('|'))
    const r2 = await ask(B, 'withdraw all'); note('withdraw all at 1 ->', r2.join(' '))
    assert(await hearts(B) === 1 && count(B, 'golden_apple') === 8, 'hearts changed after refusal')
    assert(B.health <= 2.01, 'max health bar did not follow the bank: ' + B.health)
    return r.join(' ')
  })

  await cmd(ADM, 'execute in minecraft:overworld run tp @s -2.5 201 0.5')
  await delay(500)
  await scenario('05 Spawn Guy: +1 once/day, withdraw cheese blocked', async () => {
    await ask(ADM, 'leaf spawnguy', 1500); await delay(1500)
    await place(B, -1.5, 0.5); await delay(800)
    const guy = B.nearestEntity(e => e.name === 'villager'); assert(guy, 'Guy villager not visible')
    // Beta total = 1 in bank + 8 withdrawn = 9 < 10: eligible, real right-click.
    const n = B.lines.length; await B.lookAt(guy.position.offset(0, 1, 0), true); await delay(400); rightClick(B, guy); await delay(1200)
    const said = B.lines.slice(n).join(' | '); note(said)
    assert(await hearts(B) === 2, 'right-click gave no heart: ' + said)
    const r = (await ask(B, 'leaf daily', 900)).join(' ')
    assert(await hearts(B) === 2 && /took out|Come back|already/i.test(r), '2nd claim not refused: ' + r)
    // Eat the 8 hearts back (10 in bank), die once to 9, the daily cap (24h) must refuse.
    await eat(B, 8); assert(await hearts(B) === 10, 'eating 8 hearts did not give 10')
    await cmd(ADM, 'kill StressBeta'); await waitHealthy(B); await delay(1000)
    assert(await hearts(B) === 9, 'after /kill Beta not at 9')
    await place(B, 2.5)
    const r2 = (await ask(B, 'leaf daily', 900)).join(' ')
    assert(/Come back in/i.test(r2) && await hearts(B) === 9, 'daily cap not enforced: ' + r2)
    // Cheese: Alpha 11 hearts withdraws 5 (bank 6 < 10 but 11 total) and must not get the Guy's heart.
    await cmd(A, 'withdraw 5'); await delay(800)
    const r3 = (await ask(A, 'leaf daily', 900)).join(' ')
    assert(/took out|Eat them first/i.test(r3) && await hearts(A) === 6, 'withdraw cheese not blocked: ' + r3)
    await eat(A, 5); assert(await hearts(A) === 11, 'Alpha eat-back failed')
    return 'right-click +1; 2nd refused; daily cap: ' + r2 + ' / cheese: ' + r3
  })

  await scenario('06 Season Shrine: combat block, switch, cooldown', async () => {
    await place(ADM, -2.5, 3.5); await delay(600)
    const a = await ask(ADM, 'leaf shrine add'); note(a.join(' '))
    await place(B, -2.5, 2.5); await place(A, -0.5, 2.5)
    const cur = await season(B); const target = cur === 'Summer' ? 'winter' : 'summer'
    await hit(A, B, 1)                                    // one real PvP hit puts both in combat
    const r1 = (await ask(B, `leaf season ${target}`, 900)).join(' ')
    assert(/middle of a fight/i.test(r1), 'swap allowed in combat: ' + r1)
    await delay(16000)
    const r2 = (await ask(B, `leaf season ${target}`, 900)).join(' ')
    assert(/You are \w+ now/i.test(r2) && (await season(B)).toLowerCase() === target, 'swap failed: ' + r2)
    const other = target === 'summer' ? 'fall' : 'spring'
    const r3 = (await ask(B, `leaf season ${other}`, 900)).join(' ')
    assert(/more to settle/i.test(r3), 'shrine cooldown not enforced: ' + r3)
    const rr = await ask(ADM, 'leaf shrine remove'); note(rr.join(' '))
    return `${cur} -> ${target}; combat: ${r1}; cd: ${r3}`
  })

  async function power(bot, s) {
    await ask(ADM, `leaf setseason ${bot.username} ${s}`)
    const n = bot.lines.length, strip = l => l.filter(x => !x.startsWith('[Server hooks]')).join(' | ')
    let first, second
    if (s === 'fall') {            // Fall dashes only in the air: jump, then press F twice inside the same jump
      bot.setControlState('jump', true); await delay(250); bot.setControlState('jump', false)
      swap(bot); await delay(120); const m = bot.lines.length; swap(bot); await delay(1500)
      first = strip(bot.lines.slice(n, m)); second = strip(bot.lines.slice(m))
    } else {
      swap(bot); await delay(1500); const m = bot.lines.length; swap(bot); await delay(1500)
      first = strip(bot.lines.slice(n, m)); second = strip(bot.lines.slice(m))
    }
    assert(first && !/recharg|only in the air/i.test(first), `${s} first use: "${first}"`)
    assert(/recharg/i.test(second), `${s} 2nd use not refused: "${second}"`)
    const left = Number((second.match(/(\d+)s left/) || [])[1]); assert(left >= 50 && left <= 60, `${s} cooldown is not ~60s: "${second}"`)
    return [s, first, second]
  }
  let seasons = []
  await scenario('07a season powers + 60s cooldown (A=winter, B=spring)', async () => {
    for (const b of [A, B]) { await place(b, b === A ? 0.5 : 2.5); await cmd(ADM, `effect clear ${b.username}`) }
    const x = await power(A, 'winter'), y = await power(B, 'spring'); seasons.push(x, y)
    return x.join(' / ') + ' // ' + y.join(' / ')
  })
  await scenario('07b cooldown expires after 60s; A=summer, B=fall', async () => {
    await delay(61000)
    const x = await power(A, 'summer'), y = await power(B, 'fall'); seasons.push(x, y)
    return x.join(' / ') + ' // ' + y.join(' / ')
  })

  await scenario('08 1-of-1 Mace (admin_maces=1)', async () => {
    const r1 = (await ask(ADM, 'leafadmin givemace StressAlpha', 1500)).join(' '); note(r1)
    await delay(800); assert(count(A, 'mace') === 1, 'Alpha has no mace after first givemace: ' + r1)
    const r2 = (await ask(ADM, 'leafadmin givemace StressBeta', 1500)).join(' '); note(r2)
    await delay(800); assert(count(B, 'mace') === 0, 'second mace was issued: ' + r2)
    await cmd(ADM, 'give StressBeta minecraft:mace'); await delay(4500)
    assert(count(B, 'mace') === 0, 'untagged /give mace not removed by sweep')
    assert(count(A, 'mace') === 1, 'admin mace disappeared')
    return `issue1: ${r1} | issue2: ${r2}`
  })

  await scenario('09 0 hearts -> ghost-out at spawn, damage cancelled', async () => {
    await place(B, 2.5)
    await cmd(B, 'withdraw all'); await delay(800); assert(await hearts(B) === 1, 'Beta not at 1')
    const n = B.lines.length
    await cmd(ADM, 'kill StressBeta'); await waitHealthy(B); await delay(1500)
    const msg = B.lines.slice(n).join(' | '); assert(/out of hearts/i.test(msg), 'no out message: ' + msg)
    assert((await ask(ADM, 'leaf out')).join(' ').includes('StressBeta'), 'not in /leaf out list')
    await cmd(ADM, 'tp StressBeta 30 201 30'); await delay(4500)   // must be pulled back to spawn
    const p = B.entity.position, d = Math.hypot(p.x - SPAWN.x, p.z - SPAWN.z)
    assert(d < 8, `ghost not held at spawn, ${d.toFixed(1)} blocks away at ${p}`)
    const hp = B.health; await cmd(ADM, 'damage StressBeta 6'); await delay(1500)
    assert(B.health >= hp - 0.01, `ghost took damage ${hp} -> ${B.health}`)
    const st = (await ask(B, 'leaf status')).join(' '); assert(/out of hearts/i.test(st), 'status: ' + st)
    return `held ${d.toFixed(1)} blocks from spawn, damage cancelled`
  })

  await scenario('10 /revive returns Beta to playable state', async () => {
    await ask(ADM, 'leaf reviveitem StressAlpha'); await delay(800)
    const tok = A.inventory.items().find(i => i.name === 'heart_of_the_sea'); assert(tok, 'Alpha has no revive token')
    await A.equip(tok, 'hand'); await delay(400)
    const n = B.lines.length
    await cmd(A, 'revive StressBeta'); await delay(1500)
    assert(count(A, 'heart_of_the_sea') === 0, 'token not consumed')
    const h = await hearts(B); assert(h === 3, `revived hearts ${h}`)
    await place(B, 2.5); await delay(4500)
    const p = B.entity.position; assert(Math.hypot(p.x - 2.5, p.z - 0.5) < 3, 'Beta still held at spawn: ' + p)
    const hp = B.health; await cmd(ADM, 'damage StressBeta 4'); await delay(1500)
    assert(B.health < hp - 1, `revived Beta cannot be hurt ${hp} -> ${B.health}`)
    return `back with ${h} hearts, free, damageable; ${B.lines.slice(n).filter(s => /back/i.test(s)).join(' ')}`
  })

  await scenario('11 relog: ghost-out and hearts survive a disconnect', async () => {
    await place(B, 2.5); await cmd(B, 'withdraw all'); await delay(600)
    await cmd(ADM, 'kill StressBeta'); await waitHealthy(B); await delay(1200)
    assert((await hearts(B)) === 0, 'Beta not out before relog')
    const ha = await hearts(A)
    A.end(); B.end(); await delay(1500)
    A = await connect('StressAlpha'); B = await connect('StressBeta')
    const hb2 = (await ask(B, 'leaf status')).join(' '), ha2 = await hearts(A)
    assert(/out of hearts/i.test(hb2), 'Beta not out after relog: ' + hb2)
    assert(ha2 === ha, `Alpha hearts changed over relog ${ha} -> ${ha2}`)
    await cmd(ADM, 'tp StressBeta 30 201 30'); await delay(4500)
    const p = B.entity.position, d = Math.hypot(p.x - SPAWN.x, p.z - SPAWN.z)
    assert(d < 8, `relogged ghost not held at spawn (${d.toFixed(1)} away)`)
    await ask(ADM, 'leaf pardon StressBeta'); await delay(800)
    assert((await hearts(B)) >= 1, 'pardon did not bring Beta back')
    return `Beta still out + held after relog, Alpha ${ha2} hearts kept, pardon works`
  })

  await cmd(ADM, `gamerule keep_inventory ${keepWas}`)
  console.log('\n=== RESULTS ==='); for (const r of results) console.log(r[1], '|', r[0], '|', String(r[2]).slice(0, 160))
  console.log('SEASONS', JSON.stringify(seasons))
  const bad = results.filter(r => r[1] === 'FAIL').length
  for (const b of [A, B, ADM]) b.end()
  process.exit(bad ? 1 : 0)
})().catch(e => { console.error('FATAL', e); process.exit(2) })
