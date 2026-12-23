// Shared helpers for the L18 combat anticheat bots (L18-REACH, L18-SIGHT, L18-AURA, L18-RATES, L18-USE).
//
// The server logs `[anticheat] combat checks: reach=cancel, ...` at start and one
// `[anticheat] <player> <check> cancelled|flagged (...)` line a second per tripped check.
// A bot decides what it must see from those: a check on `cancel` must stop the cheat
// (the action has no effect), a check on `log` must only flag it (the action works), and
// the LEGAL action must always work. A cancelled legal action is a failure.
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { command, waitFor, delay } = require('../lib')
const { platform, assert, makeSections } = require('../tier2')
const { entityNumbers, joinSecond } = require('./combat-lib')

const LOG = path.join(os.homedir(), `pumpkin-e2e-${process.env.E2E_SLOT}`, 'logs/latest.log')
const logLines = () => fs.readFileSync(LOG, 'utf8').split('\n')

// What the server runs: the last `combat checks:` line it logged.
function modes() {
  const line = logLines().filter(l => l.includes('[anticheat] combat checks:')).pop()
  assert(line, `no "[anticheat] combat checks:" line in ${LOG}: the server did not start with the L18 build`)
  return Object.fromEntries(line.split('combat checks:')[1].split(',').map(p => p.trim().split('=')))
}
// `L18_FORCE=cancel` documents a run where the harness set every key to cancel.
// L17 no_fall = setback (the default) replaces the client's ground claim with the server's, so faked fall
// packets never reach the critical check: no critical lands and the L18 line is not written.
const serverGround = () => {
  try {
    const props = fs.readFileSync(path.join(os.homedir(), `pumpkin-e2e-${process.env.E2E_SLOT}`, 'server.properties'), 'utf8')
    const m = props.match(/^horizon-anticheat-no-fall=(.*)$/m)
    return !m || m[1].trim() === 'setback'
  } catch (e) { return true }
}
const expectCancel = key => modes()[key] === 'cancel'
const trips = (who, key) => logLines().filter(l => l.includes(`[anticheat] ${who} ${key} `)).length
const verdicts = []
function report(name, ok, detail = '') {
  verdicts.push([name, ok])
  console.log(`RESULT ${name}: ${ok ? 'PASS' : 'FAIL'} ${detail}`)
}

async function health(bot, selector) {
  return (await entityNumbers(bot, selector, ['Health'])).Health
}
// A whole number in a command is the middle of its block (3 -> 3.5): always write a decimal point.
const coord = n => Number.isInteger(n) ? n.toFixed(1) : String(n)
async function spawnTarget(bot, tag, x, y, z, type = 'iron_golem') {
  await command(bot, `kill @e[tag=${tag}]`)
  await command(bot, `summon minecraft:${type} ${coord(x)} ${coord(y)} ${coord(z)} {NoAI:1b,Silent:1b,PersistenceRequired:1b,Tags:["${tag}","l18"]}`)
  const entity = await waitFor(() => Object.values(bot.entities).find(e => e.name === type &&
    e.position.distanceTo({ x, y, z }) < 0.6), 8000, `${type} ${tag} did not appear`)
  return entity
}
// Full-charge attack (the charge and the 10-tick invulnerability both reset in 0.7 s). Returns
// whether it hurt.
async function hit(bot, entity, selector, { aim = true, send, wait = 900 } = {}) {
  await delay(wait)
  const before = await health(bot, selector)
  if (aim) { await bot.lookAt(entity.position.offset(0, entity.height * 0.5, 0), true); await delay(150) }
  if (send) send(entity); else bot.attack(entity)
  await delay(450)
  const after = await health(bot, selector)
  return { before, after, hurt: before - after > 0.4, dealt: before - after }
}
// Survival on the platform, nothing held, a quiet world.
async function arena(bot) {
  await platform(bot)
  await command(bot, 'gamerule spawn_mobs false')
  await command(bot, 'gamerule natural_health_regeneration false')
  await command(bot, 'difficulty normal')
  await command(bot, 'kill @e[tag=l18]')
  await command(bot, 'clear @s')
  await command(bot, 'gamemode survival @s')
  await waitFor(() => bot.entity.onGround, 8000, 'bot not on the ground')
  await delay(500)
}
// A second survival player to hit. Players are hit by id with no pick (the mob path rotates the attacker to
// the mob and picks at 3.0), so reach, sight and aim are the server's only protection against them.
async function victim(bot, name = 'L18Vic') {
  const other = await joinSecond(bot, name)
  await command(bot, `gamemode survival ${name}`)
  await delay(3500) // the victim's spawn protection
  return { name, bot: other }
}
// Put the victim at `pos`, let the server's position history settle on it, aim (or not) and hit once.
async function strike(bot, v, pos, { aim = true, face, wait = 1300, pre, send } = {}) {
  await command(bot, `effect give ${v.name} minecraft:instant_health 1 10 true`)
  await command(bot, `tp ${v.name} ${pos.map(coord).join(' ')}`)
  await waitFor(() => Math.hypot(v.bot.entity.position.x - pos[0], v.bot.entity.position.z - pos[2]) < 0.4 &&
    v.bot.entity.onGround, 20000, 'victim did not settle')
  // A fixed view is taken before the wait: the server forgives a flick over the last 0.8 s.
  if (face) await bot.lookAt(face, true)
  await delay(wait)
  const e = await waitFor(() => bot.entities[v.bot.entity.id], 5000, 'victim not visible to the attacker')
  const before = await health(bot, v.name)
  if (!face && aim) await bot.lookAt(e.position.offset(0, 0.9, 0), true)
  await delay(200)
  if (pre) await pre(e)
  if (send) send(e); else bot.attack(e)
  await delay(500)
  const after = await health(bot, v.name)
  return { before, after, hurt: before - after > 0.4, dealt: before - after, entity: e }
}
async function holdSword(bot) {
  await command(bot, 'give @s minecraft:iron_sword 1')
  const sword = await waitFor(() => bot.inventory.items().find(i => i.name === 'iron_sword'), 5000, 'sword not received')
  bot.setQuickBarSlot(sword.slot - 36)
  await delay(300)
}
async function finish(bot, sectionsFailed) {
  await command(bot, 'kill @e[tag=l18]')
  const bad = verdicts.filter(v => !v[1]).map(v => v[0])
  if (sectionsFailed.length || bad.length) throw new Error(`failed: ${bad.join(', ')} ${sectionsFailed.join(' || ')}`)
}
const blockPlace = (bot, pos, face = 1, hand = 0) => bot._client.write('block_place', {
  location: pos, direction: face, hand, cursorX: 0.5, cursorY: face === 1 ? 1 : 0.5, cursorZ: 0.5,
  insideBlock: false, sequence: 0, worldBorderHit: false,
})

module.exports = { serverGround, modes, expectCancel, trips, report, health, spawnTarget, hit, arena, finish, holdSword, blockPlace, victim, strike, coord,
  platform, assert, makeSections, command, waitFor, delay, joinSecond, entityNumbers, logLines }
