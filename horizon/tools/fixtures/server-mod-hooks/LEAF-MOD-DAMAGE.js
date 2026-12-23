const { runCheck, arena, command, waitFor, delay, connect } = require('../lib')
// The fixture's policy is per victim; baseline fixture accepts the command
// even before the server has the hook, so the red assertion measures damage.
runCheck('LEAF-MOD-DAMAGE', async bot => {
  const lines = []
  bot.on('messagestr', s => lines.push(s))
  async function policy(mode) {
    lines.length = 0
    await command(bot, `incoming ${mode}`)
    await waitFor(() => lines.some(s => s.includes(`incoming ${mode}`)), 4000, `policy ${mode}`)
  }
  async function heal() {
    await command(bot, 'effect clear @s')
    await command(bot, 'effect give @s instant_health 1 10 true')
    await waitFor(() => bot.health === 20, 4000, 'full health')
    await delay(600)
  }
  await arena(bot)
  await command(bot, 'clear @s')
  await command(bot, 'inv take offhand 64')
  await heal()
  await policy('half')
  await command(bot, 'damage @s 6 minecraft:generic')
  await delay(300)
  if (bot.health !== 17) throw new Error(`incoming half: expected 17 health, got ${bot.health}`)
  await waitFor(() => lines.some(s => s.includes('damage victim=HarnessBot attacker=none source=minecraft:generic amount=6')), 4000, 'victim, absent attacker, type and original amount')
  console.log('PASS incoming hook receives victim/source/amount and changes 6 damage to 3')

  await heal()
  await policy('cancel')
  await command(bot, 'damage @s 6 minecraft:generic')
  await delay(300)
  if (bot.health !== 20) throw new Error(`cancelled damage changed health to ${bot.health}`)
  console.log('PASS zero cancels incoming damage')

  // The mod API's queued damage must reach the same hook, including custom types.
  await command(bot, 'control damage 4 fixture:probe true')
  await delay(300)
  if (bot.health !== 20) throw new Error('queued mod damage bypassed cancellation')
  await waitFor(() => lines.some(s => s.includes('source=fixture:probe amount=4')), 4000, 'custom mod damage type')
  console.log('PASS queued mod damage also reaches the hook')

  // No damage may alter health, armor, hurt timers or knockback on cancellation.
  const guest = await connect(() => {}, 'LeafGuest')
  try {
    await command(bot, 'tp LeafGuest 0.5 201 2.5')
    await command(bot, 'gamemode survival LeafGuest')
    await delay(700)
    lines.length = 0
    const victim = Object.values(guest.entities).find(e => e.username === bot.username)
    if (!victim) throw new Error('attacker cannot see victim')
    guest.attack(victim)
    await waitFor(() => lines.some(s => s.includes('attacker=LeafGuest') && s.includes('source=minecraft:player_attack')), 4000, 'melee causing player identity')
    if (bot.health !== 20) throw new Error('melee bypassed cancellation')
    console.log('PASS real melee supplies the attacker and can be cancelled')
  } finally { guest.end() }

  lines.length = 0
  await command(bot, 'tp @s 0.5 215 0.5')
  await waitFor(() => bot.entity.position.y > 203 && !bot.entity.onGround, 4000, 'airborne')
  await waitFor(() => bot.entity.onGround && bot.entity.position.y < 205, 10000, 'landed')
  await waitFor(() => lines.some(s => s.includes('source=minecraft:fall')), 4000, 'fall damage hook')
  if (bot.health !== 20) throw new Error('fall damage bypassed cancellation')
  console.log('PASS environmental fall damage reaches the same hook')
  for (const invalid of ['nan', 'negative', 'infinite']) {
    await heal()
    await policy(invalid)
    await command(bot, 'damage @s 4 minecraft:generic')
    await delay(300)
    if (bot.health !== 16) throw new Error(`invalid ${invalid} result was accepted: health ${bot.health}`)
    console.log(`PASS invalid ${invalid} result preserves original damage`)
  }
  await policy('pass')
})
