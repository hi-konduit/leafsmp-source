const crypto = require('crypto')
const { connect, runCheck, command, waitFor, delay } = require('../lib')

// [anti_seed], every option on in a new world: the hashed seed a client gets is
// not the seed's hash, stays the same across joins and dimensions, a non-operator
// cannot ask for the seed, and the world
// still plays: /locate leads to a real village and stronghold, and the End's
// crystals stand on their pillars.
const VILLAGE = new Set(['bell', 'hay_block', 'composter', 'lectern', 'smoker', 'blast_furnace',
  'fletching_table', 'cartography_table', 'barrel', 'farmland', 'white_bed'])

function vanillaHash(seed) {
  const bytes = Buffer.alloc(8)
  bytes.writeBigInt64LE(seed)
  return crypto.createHash('sha256').update(bytes).digest().readBigInt64LE(0)
}
function long(value) {
  if (typeof value === 'bigint') return value
  if (Array.isArray(value)) return BigInt.asIntN(64, (BigInt(value[0]) << 32n) | BigInt(value[1] >>> 0))
  if (typeof value === 'number') return BigInt(value)
  throw new Error(`no hashed seed in packet: ${JSON.stringify(value)}`)
}
function observer(name) {
  const seen = { login: null, respawn: [] }
  const hashed = packet => long((packet.worldState ?? packet).hashedSeed)
  return connect(bot => {
    bot._client.once('login', packet => { seen.login = hashed(packet) })
    bot._client.on('respawn', packet => { seen.respawn.push(hashed(packet)) })
  }, name).then(bot => ({ bot, seen }))
}

runCheck('ANTI-SEED', async bot => {
  const failures = []
  const expect = (name, ok, detail = '') => {
    if (!ok) failures.push(name)
    console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` (${detail})` : ''}`)
  }
  const reply = async (text, pattern) => {
    let found = null
    const listen = message => { found ||= message.toString().match(pattern) }
    bot.on('message', listen)
    try {
      await command(bot, text)
      await waitFor(() => found, 90000, `no reply to /${text}`)
      return found
    } finally { bot.removeListener('message', listen) }
  }

  const seed = BigInt((await reply('seed', /Seed: \[(-?\d+)\]/))[1])
  const real = vanillaHash(seed)
  const first = await observer('AntiSeedA')
  const hash = first.seen.login
  expect('login packet carried a hashed seed', hash !== null)
  expect('the login hashed seed is not the vanilla hash', hash !== real, `sent ${hash}, vanilla ${real}`)
  expect('the login hashed seed is not zero', hash !== 0n)

  await command(bot, `execute in minecraft:the_nether run tp ${first.bot.username} 0 100 0`)
  await waitFor(() => first.seen.respawn.length > 0, 20000, 'no respawn packet')
  expect('the respawn packet sends the same value', first.seen.respawn.every(v => v === hash))
  first.bot.end()
  await delay(500)
  const second = await observer('AntiSeedB')
  expect('a later join gets the same value', second.seen.login === hash)
  const answers = []
  const listen = message => answers.push(message.toString())
  second.bot.on('message', listen)
  await command(second.bot, 'seed')
  const refused = () => answers.some(text => /unknown|incomplete|permission/i.test(text))
  await waitFor(() => refused() || answers.some(text => text.includes(`${seed}`)), 10000, 'no reply to a non-op /seed').catch(() => {})
  expect('/seed is refused to a non-operator', refused() && !answers.some(text => text.includes(`${seed}`)), answers.join(' | '))
  second.bot.end()

  await command(bot, 'gamemode creative @s')
  const [, x, z] = await reply('locate structure #minecraft:village', /\[(-?\d+), ~, (-?\d+)\]/)
  await command(bot, `tp @s ${x} 150 ${z}`)
  await delay(1000)
  let found = null
  try {
    found = await waitFor(() => bot.findBlock({ matching: b => VILLAGE.has(b.name), maxDistance: 96 }), 45000, 'no village blocks')
  } catch {}
  expect('/locate leads to a real village', !!found, found ? `${found.name} at ${found.position}, located ${x} ${z}` : `located ${x} ${z}`)

  const ring = await reply('locate structure minecraft:stronghold', /\[(-?\d+), ~, (-?\d+)\]/)
  expect('/locate finds a stronghold', !!ring, ring?.[0])

  await command(bot, 'execute in minecraft:the_end run tp @s 0 100 0')
  await delay(3000)
  const crystals = () => Object.values(bot.entities).filter(e => e.name === 'end_crystal')
  try { await waitFor(() => crystals().length > 0, 45000, 'no crystals') } catch {}
  expect('the End has crystals', crystals().length > 0, `${crystals().length} seen`)
  const seated = crystals().filter(e => {
    const below = bot.blockAt(e.position.floored().offset(0, -1, 0))
    return below?.name === 'bedrock' || below?.name === 'fire'
  })
  expect('crystals stand on their pillars', crystals().length > 0 && seated.length > 0,
    `${seated.length} of ${crystals().length}`)
  await command(bot, 'execute in minecraft:overworld run tp @s 0 120 0')

  if (failures.length) throw new Error(`failed: ${failures.join('; ')}`)
}, { timeoutMs: 360000 })
