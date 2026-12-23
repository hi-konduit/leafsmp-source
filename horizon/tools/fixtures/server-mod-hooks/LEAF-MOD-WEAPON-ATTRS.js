const { runCheck, arena, command, delay, waitFor, connect } = require('../lib')

// Record real client attributes through ViaProxy, then exercise server combat.
runCheck('LEAF-MOD-WEAPON-ATTRS', async bot => {
  await arena(bot)
  await command(bot, 'clear @s')
  await command(bot, 'effect clear @s')
  await command(bot, 'attribute @s minecraft:attack_speed base set 4')
  await command(bot, 'attribute @s minecraft:attack_damage base set 1')
  await command(bot, 'attribute @s minecraft:scale base set 1')
  bot.setQuickBarSlot(0)
  const packets = []
  bot._client.on('entity_update_attributes', p => {
    if (p.entityId === bot.entity.id) packets.push(p)
  })
  function attribute(name) {
    return Object.entries(bot.entity.attributes).find(([key]) =>
      key.replace(/^minecraft:/, '').replace(/^(generic|player)\./, '') === name)?.[1]
  }
  function value(name) {
    const a = attribute(name)
    if (!a) throw new Error(`missing ${name}: ${JSON.stringify(bot.entity.attributes)}`)
    let n = a.value
    for (const m of a.modifiers) if (m.operation === 0) n += m.amount
    const base = n
    for (const m of a.modifiers) if (m.operation === 1) n += base * m.amount
    for (const m of a.modifiers) if (m.operation === 2) n *= 1 + m.amount
    return n
  }
  async function measure(label, item, speed, damage) {
    await command(bot, `item replace entity @s weapon.mainhand with minecraft:${item}`)
    await delay(600)
    const result = { label, speed: value('attack_speed'), damage: attribute('attack_damage') ? value('attack_damage') : null,
      attributes: bot.entity.attributes, packets: packets.splice(0) }
    console.log(JSON.stringify(result))
    if (process.env.L7_BEFORE !== '1' &&
        (Math.abs(result.speed - speed) > 0.00001 || (result.damage !== null && Math.abs(result.damage - damage) > 0.00001))) {
      throw new Error(`${label}: expected speed=${speed}, damage=${damage}; got ${result.speed}, ${result.damage}`)
    }
  }
  await measure('empty', 'air', 4, 1)
  await measure('mace', 'mace', 0.6, 6)
  await measure('sword', 'diamond_sword', 1.6, 7)
  await measure('empty-again', 'air', 4, 1)
  if (process.env.L7_BEFORE === '1') return

  await command(bot, 'item replace entity @s armor.chest with minecraft:diamond_chestplate')
  await waitFor(() => value('armor') === 8, 4000, 'diamond chestplate gives 8 armor')
  await command(bot, 'item replace entity @s armor.chest with minecraft:air')
  await waitFor(() => value('armor') === 0, 4000, 'removing chestplate clears armor')
  console.log('PASS chestplate attribute added and removed')

  await command(bot, 'item replace entity @s hotbar.1 with minecraft:mace')
  bot.setQuickBarSlot(1)
  await waitFor(() => Math.abs(value('attack_speed') - 0.6) < 0.00001, 4000, 'hotbar switch equips mace')
  await command(bot, 'attribute @s minecraft:attack_speed base set 4')
  await command(bot, 'attribute @s minecraft:attack_damage base set 1')
  await command(bot, 'attribute @s minecraft:scale base set 1')
  bot.setQuickBarSlot(0)
  await waitFor(() => value('attack_speed') === 4, 4000, 'hotbar switch removes mace')
  console.log('PASS hotbar selection adds and removes weapon attributes')

  const guest = await connect(() => {}, 'LeafGuest')
  try {
    await command(bot, 'clear LeafGuest')
    await command(bot, 'effect clear LeafGuest')
    await command(bot, 'gamemode survival LeafGuest')
    await command(bot, 'gamerule naturalRegeneration false')
    await command(bot, 'item replace entity @s weapon.mainhand with minecraft:diamond_sword')
    async function reset() {
      await command(bot, 'tp @s 0.5 201 0.5')
      await command(bot, 'tp LeafGuest 0.5 201 2.5')
      await command(bot, 'effect give LeafGuest instant_health 1 10 true')
      await waitFor(() => guest.health === 20, 4000, 'target healed')
      await delay(1100)
    }
    await reset()
    let target = Object.values(bot.entities).find(e => e.username === 'LeafGuest')
    if (!target) throw new Error('target not tracked')
    bot.attack(target)
    await waitFor(() => guest.health < 20, 4000, 'charged hit damages target')
    const charged = 20 - guest.health
    await reset()
    // Swing on air resets attack strength, without starting target hurt immunity.
    bot.swingArm()
    await delay(60)
    target = Object.values(bot.entities).find(e => e.username === 'LeafGuest')
    bot.attack(target)
    await waitFor(() => guest.health < 20, 4000, 'spam hit damages target')
    const spam = 20 - guest.health
    if (!(charged > spam && charged >= 6)) throw new Error(`charged=${charged}, spam=${spam}`)
    console.log(`PASS fully charged diamond sword=${charged}, spam=${spam}`)
  } finally {
    guest.end()
    await command(bot, 'gamerule naturalRegeneration true')
    await command(bot, 'clear @s')
  }
})
