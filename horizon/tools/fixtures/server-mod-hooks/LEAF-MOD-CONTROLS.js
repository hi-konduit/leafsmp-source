const fs = require('node:fs')
const path = require('node:path')
const { Vec3 } = require('vec3')
const { runCheck, arena, command, waitFor, delay } = require('../lib')
const { layout } = require('../slot')

runCheck('LEAF-MOD-CONTROLS', async bot => {
  const eventsFile = path.join(layout().dir, 'logs/LEAF-MOD-CONTROLS.events.jsonl')
  const messages = () => {
    if (!fs.existsSync(eventsFile)) return []
    return fs.readFileSync(eventsFile, 'utf8')
      .trim().split('\n').filter(Boolean).map(JSON.parse).filter(e => e.type === 'chat').map(e => e.text)
  }
  const failures = []
  async function expect(name, condition) {
    try { await waitFor(condition, 5000, name); console.log(`PASS ${name}`) }
    catch (err) { failures.push(`${name}: ${err.message}`); console.log(`FAIL ${name}: ${err.message}`) }
  }
  const has = text => messages().some(s => s.includes(text))

  await arena(bot)

  // 1. Teleport player to specific coordinates and yaw/pitch
  await command(bot, 'control tp minecraft:overworld 10.5 201.0 10.5 90 0')
  await expect('teleport coordinates and rotation', () => {
    const p = bot.entity.position
    return has('control tp ok=true') && Math.abs(p.x - 10.5) < 1.0 && Math.abs(p.z - 10.5) < 1.0
  })

  // 2. Set velocity upwards
  let receivedVelocity = null
  bot._client.on('entity_velocity', packet => {
    if (packet.entityId === bot.entity.id) {
      receivedVelocity = packet
    }
  })
  await command(bot, 'control vel 0.0 0.8 0.0')
  await expect('set-velocity imparts upwards motion', () => {
    return has('control vel ok=true') && (receivedVelocity !== null || bot.entity.position.y > 201.2 || bot.entity.velocity.y > 0.1)
  })

  // Wait to land back on arena ground
  await waitFor(() => bot.entity.onGround && Math.abs(bot.entity.position.y - 201.0) < 0.2, 5000, 'land on ground')

  // 3. Armor-bypassing damage with source
  const startHealth = bot.health
  await command(bot, 'control damage 4.0 minecraft:magic true')
  await expect('armor-bypassing damage reduces health', () => {
    return has('control damage ok=true') && bot.health <= startHealth - 3.9
  })

  // Heal back up
  await command(bot, 'effect give @s instant_health 1 5 true')
  await waitFor(() => bot.health >= 20, 5000, 'heal to full')

  // 4. Add max_health modifier
  await command(bot, 'control maxhealth add test_health 10.0')
  await expect('add-max-health-modifier', () => has('control maxhealth add ok=true id=test_health amount=10'))

  // 5. Remove max_health modifier
  await command(bot, 'control maxhealth remove test_health')
  await expect('remove-max-health-modifier', () => has('control maxhealth remove ok=true id=test_health'))

  // 6. Apply status effect (speed)
  await command(bot, 'control effect apply speed 200 1 true')
  await expect('apply-effect applies effect', () => has('control effect apply ok=true effect=speed'))

  // 7. Clear specific status effect (speed)
  await command(bot, 'control effect clear speed')
  await expect('clear-effect removes specific effect', () => has('control effect clear ok=true effect=speed'))

  // 8. Clear all status effects
  await command(bot, 'control effect apply regeneration 200 0 true')
  await waitFor(() => has('control effect apply ok=true effect=regeneration'), 5000, 'applied regen')
  await command(bot, 'control effect clearall')
  await expect('clear-all-effects clears all effects', () => has('control effect clearall ok=true'))

  // 9. Freeze movement for N ticks
  await command(bot, 'control freeze 40')
  await waitFor(() => has('control freeze ok=true ticks=40'), 5000, 'freeze command acknowledged')
  const freezePos = bot.entity.position.clone()
  bot.setControlState('forward', true)
  await delay(600)
  const duringPos = bot.entity.position.clone()
  await expect('freeze holds player in place during frozen ticks', () => freezePos.distanceTo(duringPos) < 0.2)

  // Freeze lasts 40 ticks (2s of server time). A loaded host ticks slower, so poll for the walk after it
  // instead of sampling once at a fixed delay.
  await delay(1800)
  await expect('freeze expires and releases movement', () => freezePos.distanceTo(bot.entity.position) > 0.5)
  bot.setControlState('forward', false)

  if (failures.length) throw new Error(failures.join('; '))
})
