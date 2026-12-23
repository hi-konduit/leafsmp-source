const { runCheck, command, waitFor, delay, Vec3 } = require('../lib')
const { village, teleport } = require('../scenarios')
// Leaf infinite trading (horizon-infinite-trading, default true): a villager trade is bought past its
// max_uses; it never locks, the use counter and demand stay at 0 and the price never moves, and the
// trade screen keeps filling the result slot after every purchase.
runCheck('L20-INFINITE-TRADING', async bot => {
  await command(bot, 'gamemode creative @s')
  await command(bot, 'execute in minecraft:overworld run tp @s 0 150 0')
  await waitFor(() => /overworld/.test(bot.game.dimension), 30000, 'did not reach Overworld')
  await village(bot)
  async function interactMerchant(merchant) {
    const point = merchant.position.offset(0, 1, 0)
    await bot.lookAt(point, true)
    bot._client.write('look', { yaw: 180 - bot.entity.yaw * 180 / Math.PI,
      pitch: -bot.entity.pitch * 180 / Math.PI,
      flags: { onGround: bot.entity.onGround, hasHorizontalCollision: false } })
    bot._client.write('use_entity', { target: merchant.id, mouse: 2, sneaking: false, hand: 0,
      x: 0, y: 1, z: 0, location: new Vec3(0, 1, 0) })
  }
  const base = bot.entity.position.floored().offset(0, 80, 0)
  const { x, y, z } = base
  try {
    await command(bot, `fill ${x - 2} ${y} ${z - 2} ${x + 4} ${y + 4} ${z + 2} minecraft:air`)
    await command(bot, `fill ${x - 2} ${y} ${z - 2} ${x + 4} ${y} ${z + 2} minecraft:stone`)
    await command(bot, `fill ${x - 2} ${y} ${z - 2} ${x + 4} ${y + 4} ${z + 2} minecraft:glass hollow`)
    await command(bot, `setblock ${x + 2} ${y + 1} ${z + 1} minecraft:composter`)
    await teleport(bot, x + 0.5, y + 1, z + 0.5)
    await command(bot, 'time set 2000')
    const existing = new Set(Object.keys(bot.entities))
    await command(bot, `summon minecraft:villager ${x + 2.5} ${y + 1} ${z + 0.5}`)
    const merchant = await waitFor(() => Object.values(bot.entities).find(e =>
      e.name === 'villager' && !existing.has(String(e.id))), 5000, 'trade villager not observed')
    let packet
    bot._client.on('trade_list', p => { packet = p })
    let nextInteraction = 0
    await waitFor(async () => {
      if (Date.now() >= nextInteraction) { nextInteraction = Date.now() + 1000; await interactMerchant(merchant) }
      return packet && bot.currentWindow
    }, 30000, 'villager did not acquire a profession and open trades')
    const Item = require('prismarine-item')(bot.registry)
    const trade = packet.trades[0]
    const input = Item.fromNotch(trade.inputItem1)
    const output = Item.fromNotch(trade.outputItem)
    const second = trade.inputItem2 ? Item.fromNotch(trade.inputItem2) : null
    const maxUses = trade.maximumNbTradeUses
    const startPrice = input.count
    console.log(`trade 0: ${input.count} ${input.name}${second?.count ? ' + ' + second.count + ' ' + second.name : ''} -> ${output.count} ${output.name}, max uses ${maxUses}`)
    bot.closeWindow(bot.currentWindow)
    const rounds = maxUses + 4
    for (let i = 1; i <= rounds; i++) {
      await command(bot, 'clear @s')
      await command(bot, `give @s minecraft:${input.name} ${input.count}`)
      if (second?.count) await command(bot, `give @s minecraft:${second.name} ${second.count}`)
      await waitFor(() => bot.inventory.items().some(it => it.name === input.name && it.count >= input.count), 5000, `payment ${i}`)
      packet = null
      await interactMerchant(merchant)
      await waitFor(() => packet && bot.currentWindow, 5000, `trade window ${i}`)
      const t = packet.trades[0]
      if (t.tradeDisabled) throw new Error(`trade locked on round ${i} (uses ${t.nbTradeUses}/${t.maximumNbTradeUses})`)
      if (t.nbTradeUses !== 0) throw new Error(`round ${i}: use counter ${t.nbTradeUses}, expected 0`)
      if (t.demand !== 0) throw new Error(`round ${i}: demand ${t.demand}, expected 0`)
      const price = Item.fromNotch(t.inputItem1).count
      if (price !== startPrice) throw new Error(`round ${i}: price ${price}, expected ${startPrice}`)
      const window = bot.currentWindow
      window.selectedTrade = { ...t, inputItem1: { ...input, count: price }, inputItem2: second, hasItem2: !!second?.count }
      bot._client.write('select_trade', { slot: 0 })
      await waitFor(() => window.slots[2]?.name === output.name, 5000, `result slot filled on round ${i}`)
      await bot.clickWindow(2, 0, 0)
      await bot.clickWindow(window.firstEmptyInventorySlot(), 0, 0)
      // The screen must update after the purchase: payment is gone, so the result slot empties.
      await waitFor(() => !window.slots[2], 5000, `result slot emptied after purchase ${i}`)
      bot.closeWindow(window)
      if (!bot.inventory.items().some(it => it.name === output.name && it.count >= output.count)) throw new Error(`round ${i}: ${output.name} missing`)
      if (i === maxUses || i === rounds) console.log(`PASS round ${i}/${rounds}: bought, still open (uses ${t.nbTradeUses}, demand ${t.demand}, price ${price})`)
    }
    console.log(`PASS ${rounds} purchases of a trade with ${maxUses} max uses; never locked, uses 0, demand 0, price ${startPrice}`)
    await delay(500)
  } finally {
    if (bot.currentWindow) bot.closeWindow(bot.currentWindow)
    await command(bot, 'kill @e[type=minecraft:villager,distance=..8]')
    await command(bot, `fill ${x - 2} ${y} ${z - 2} ${x + 4} ${y + 4} ${z + 2} minecraft:air`)
  }
}, { timeoutMs: 400000 })
