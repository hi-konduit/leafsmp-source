const { runCheck, command, waitFor, delay, connect, Vec3 } = require('../lib')
const { platform } = require('../tier2')

// L27: leafsmp [spawn_zone] (default box x -46..14, y 50..320, z -78..-18). Run with the leafsmp mod
// installed in the slot and HarnessBot as an operator. Each scenario is reported separately.
//  - an OUTSIDE survival op that is teleported into the zone is pushed back out with the red actionbar
//  - an op in creative bypasses the border
//  - mobs summoned in the zone (hostile and passive) are swept; the same mobs outside stay
//  - a non-op guest that spawned inside the zone (world spawn moved into it) cannot place or break blocks
runCheck('L27-SPAWNZONE', async bot => {
  const failures = []
  const bars = []
  const lines = []
  bot.on('messagestr', (text, position) => { lines.push(text); if (position === 'game_info') bars.push(text) })
  bot.on('actionBar', msg => bars.push(msg.toString()))
  // Raw packets too: an action bar can come as set_action_bar_text or an overlay system_chat.
  bot._client.on('packet', (data, meta) => {
    if (meta.name === 'action_bar' || meta.name === 'set_action_bar_text' || (meta.name === 'system_chat' && (data.isActionBar || data.overlay))) bars.push(JSON.stringify(data))
  })
  async function scenario(name, fn) {
    try { await fn(); console.log(`PASS ${name}`) } catch (e) { failures.push(name); console.log(`FAIL ${name}: ${e.message}`) }
  }
  const inZone = p => p.x >= -46 && p.x < 15 && p.z >= -78 && p.z < -17 && p.y >= 50
  const count = type => Object.values(bot.entities).filter(e => e.name === type).length

  await platform(bot, { half: 14 })
  // Floor that straddles the zone's south face (z = -18): z -40..-14 at y 199/200, air above.
  await command(bot, 'fill -14 201 -40 14 212 -14 minecraft:air')
  await command(bot, 'fill -14 199 -40 14 200 -14 minecraft:stone')
  await command(bot, 'gamerule spawn_mobs false')
  await command(bot, 'kill @e[type=!player]')
  await command(bot, 'gamemode survival @s')
  await delay(500)

  await scenario('spawnzone status command prints the config', async () => {
    const from = lines.length
    await command(bot, 'leaf spawnzone status')
    await waitFor(() => lines.slice(from).some(l => /spawn_zone enabled=true .*-46.*50.*-78/.test(l)), 6000, 'no status line')
  })
  await scenario('outside survival op teleported into the zone is pushed back out with the red message', async () => {
    await command(bot, 'tp @s 0.5 201 -10.5'); await delay(800)          // outside: becomes OUTSIDE
    bars.length = 0
    await command(bot, 'tp @s 0.5 201 -25.5')                            // inside the zone
    await waitFor(() => !inZone(bot.entity.position), 5000, `still inside at ${bot.entity.position}`)
    await waitFor(() => bars.some(b => /re-enter spawn/.test(b)), 3000, `no actionbar; bars=${JSON.stringify(bars)}`)
  })
  await scenario('repeated entries are pushed every time', async () => {
    for (let i = 0; i < 2; i++) {
      await command(bot, 'tp @s 4.5 201 -30.5')
      await waitFor(() => !inZone(bot.entity.position), 5000, `entry ${i} not pushed, at ${bot.entity.position}`)
    }
  })
  await scenario('creative op bypasses the border', async () => {
    await command(bot, 'gamemode creative @s'); await delay(300)
    await command(bot, 'tp @s 0.5 201 -25.5'); await delay(1500)
    if (!inZone(bot.entity.position)) throw new Error(`creative op was pushed to ${bot.entity.position}`)
    await command(bot, 'tp @s 0.5 201 -10.5'); await delay(500)
    await command(bot, 'gamemode survival @s'); await delay(300)
  })
  await scenario('mobs in the zone are removed, mobs outside stay', async () => {
    const nbt = '{NoAI:1b,PersistenceRequired:1b,Silent:1b}'
    await command(bot, 'tp @s 0.5 201 -10.5'); await delay(300)
    await command(bot, `summon minecraft:zombie 0.5 201 -30.5 ${nbt}`)
    await command(bot, `summon minecraft:cow 3.5 201 -30.5 ${nbt}`)
    await command(bot, `summon minecraft:zombie 0.5 201 -12.5 ${nbt}`)
    // The sweep runs every second and may remove the zone mobs before they are seen: wait for the outside one.
    await waitFor(() => count('zombie') >= 1, 5000, 'outside zombie not observed')
    await waitFor(() => count('cow') === 0 && count('zombie') === 1, 6000, `zombies=${count('zombie')} cows=${count('cow')}`)
    await delay(1500)
    if (count('zombie') !== 1) throw new Error('the zombie outside the zone was removed too')
  })

  // Non-op guest that spawns inside the zone (status INSIDE): cannot grief.
  const name = 'LGuest' + Math.floor(Math.random() * 1e6)
  await scenario('non-op inside the zone cannot place or break blocks', async () => {
    await command(bot, 'gamerule respawn_radius 0')
    await command(bot, 'setworldspawn -16 201 -30')
    await command(bot, 'gamemode creative @s'); await command(bot, 'tp @s -16.5 201 -26.5'); await delay(800)
    const guest = await connect(() => {}, name)
    try {
      await waitFor(() => guest.entity && inZone(guest.entity.position), 20000, 'guest did not spawn in the zone')
      await command(bot, `gamemode survival ${name}`); await delay(500)
      await command(bot, `give ${name} minecraft:cobblestone 8`)
      await waitFor(() => guest.inventory.items().some(i => i.name === 'cobblestone'), 5000, 'no cobblestone')
      await guest.equip(guest.inventory.items().find(i => i.name === 'cobblestone'), 'hand')
      const target = guest.entity.position.floored().offset(0, 0, -2)
      await command(bot, `fill ${target.x} ${target.y - 1} ${target.z} ${target.x} ${target.y - 1} ${target.z} minecraft:stone`)
      await waitFor(() => guest.blockAt(target.offset(0, -1, 0))?.name === 'stone', 5000, 'floor not observed')
      await guest.lookAt(target.offset(0.5, 0, 0.5), true)
      try { await guest.placeBlock(guest.blockAt(target.offset(0, -1, 0)), new Vec3(0, 1, 0)) } catch (e) { /* server may not confirm */ }
      await delay(1500)
      await waitFor(() => guest.blockAt(target)?.name === 'air', 4000, `cobblestone stayed: ${guest.blockAt(target)?.name}`)
      // Break: the stone under the placement spot.
      const stone = guest.blockAt(target.offset(0, -1, 0))
      await guest.dig(stone).catch(() => {})
      await delay(1500)
      // Ask the server (Mineflayer's own world view keeps its predicted air when a dig is refused).
      const s = target.offset(0, -1, 0)
      console.log(`INFO guest client view of the dug block: ${guest.blockAt(s)?.name}`)
      const from = lines.length
      await command(bot, `execute if block ${s.x} ${s.y} ${s.z} minecraft:stone`)
      await waitFor(() => lines.slice(from).some(l => /Test passed/.test(l)), 4000, `server: stone gone (${lines.slice(from).join(' | ')})`)
    } finally { guest.end() }
  })
  console.log(failures.length ? `FAILED: ${failures.join(', ')}` : 'ALL PASS')
  if (failures.length) throw new Error(`${failures.length} scenario(s) failed`)
}, { timeoutMs: 240000 })
