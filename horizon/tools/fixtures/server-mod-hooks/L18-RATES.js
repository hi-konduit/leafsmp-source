const { runCheck } = require('../lib')
const { Vec3 } = require('vec3')
const L = require('./l18-lib')

// Leaf L18 rate limits: crystal, anchor and bed clicks, container clicks, totem refills.
//  * crystal: 24 obsidian blocks, one crystal each, clicked in one burst. A legal player (six, one every 100 ms)
//    gets all six. A burst gets all 24 unless `crystal-rate` is on `cancel`, which stops it at the limit (16
//    clicks a second), and the log flags it either way.
//  * face-sight: a crystal clicked onto a face behind a wall is dropped only on `face-sight` cancel.
//  * anchor and bed: bursts of clicks are flagged in the log (a cancel is a dropped click: nothing else to see).
//  * inventory: 400 drop-one clicks in a burst drop everything unless `inventory-rate` is on `cancel`; thirty
//    clicks over three seconds always work.
//  * totem: the refill is flagged, never cancelled.
runCheck('L18-RATES', async bot => {
  await L.arena(bot)
  const { section, failures } = L.makeSections(bot)
  console.log('modes', JSON.stringify(L.modes()))
  const Item = require('prismarine-item')(bot.version)
  const empty = Item.toNotch(null)
  const countCrystals = async () => Object.values(bot.entities).filter(e => e.name === 'end_crystal').length
  const flagged = (key, word) => L.logLines().filter(l => l.includes(`[anticheat] ${bot.username} ${key} ${word}`)).length
  const holdItem = async (item, count = 64) => {
    await L.command(bot, 'clear @s')
    await L.command(bot, `give @s minecraft:${item} ${count}`)
    const stack = await L.waitFor(() => bot.inventory.items().find(i => i.name === item && i.slot >= 36), 5000, `${item} not received in the hotbar`)
    bot.setQuickBarSlot(stack.slot - 36)
    await L.delay(300)
  }
  const survival = async () => { await L.command(bot, 'gamemode survival @s'); await L.delay(300) }
  // Obsidian pads two blocks apart (an end crystal is 2 wide: it blocks the pad next to it), x and z in
  // -3, -1, 1, 3 around the bot at (0.5, 201, 0.5).
  const pads = []
  for (const z of [-3, -1, 1, 3]) for (const x of [-3, -1, 1, 3]) pads.push(new Vec3(x, 200, z))
  const clear = async () => {
    await L.command(bot, 'kill @e[type=minecraft:end_crystal]')
    await L.command(bot, 'fill -6 200 -6 6 200 6 minecraft:stone')
    await L.command(bot, 'fill -6 201 -6 6 205 6 minecraft:air')
    await L.delay(400)
  }
  const setPads = async () => {
    for (const p of pads) await L.command(bot, `setblock ${p.x} ${p.y} ${p.z} minecraft:obsidian`)
    await L.delay(500)
  }

  await section('crystal-rate', async () => {
    const cancel = L.expectCancel('crystal-rate')
    await clear(); await setPads()
    await survival()
    await holdItem('end_crystal', 64)
    // Legal: six clicks, 100 ms apart.
    for (const p of pads.slice(0, 6)) { L.blockPlace(bot, p, 1); await L.delay(100) }
    await L.delay(800)
    const legal = await countCrystals()
    L.report('legal-crystals', legal === 6, `${legal} of 6 crystals`)
    L.assert(legal === 6, `six paced crystal clicks gave ${legal} crystals`)
    await L.command(bot, 'kill @e[type=minecraft:end_crystal]')
    await L.delay(1500)
    // Burst: 12 clicks on the first pad (one crystal, the rest find it taken) spend the second's allowance, then
    // the other 15 pads. All 16 crystals when the clicks are not limited, a handful when they are.
    const before = flagged('crystal-rate', cancel ? 'cancelled' : 'flagged')
    for (let i = 0; i < 12; i++) L.blockPlace(bot, pads[0], 1)
    for (const p of pads) L.blockPlace(bot, p, 1)
    await L.delay(1200)
    const burst = await countCrystals()
    L.report('crystal-burst', cancel ? burst < 12 && burst > 0 : burst === 16, `${burst} of 16 crystals, crystal-rate=${cancel ? 'cancel' : 'log'}`)
    if (cancel) L.assert(burst > 0 && burst < 12, `crystal-rate cancel: ${burst} of 16 crystals placed in a burst`)
    else L.assert(burst === 16, `crystal-rate log: ${burst} of 16 crystals placed (a log must not drop clicks)`)
    await L.delay(1100)
    const after = flagged('crystal-rate', cancel ? 'cancelled' : 'flagged')
    L.assert(after > before, 'no crystal-rate line in the log for the burst')
  })

  await section('face-sight', async () => {
    const cancel = L.expectCancel('face-sight')
    await clear()
    await survival()
    await L.command(bot, 'setblock 0 200 4 minecraft:obsidian')
    // A wall between the eyes and the obsidian's top face: stone at y 201..203 around x 0, z 3.
    await L.command(bot, 'fill -1 201 3 1 203 3 minecraft:stone')
    await holdItem('end_crystal', 4)
    await L.delay(400)
    const before = flagged('face-sight', cancel ? 'cancelled' : 'flagged')
    // Aim at the wall; click the obsidian's top face behind it. The top face is above the eye line of the
    // wall only when the wall hides the whole face: it does from here (0.5, 202.6, 0.5 looking at z 4).
    L.blockPlace(bot, new Vec3(0, 200, 4), 1)
    await L.delay(800)
    const placed = await countCrystals()
    L.report('crystal-behind-wall', cancel ? placed === 0 : placed === 1, `${placed} crystals, face-sight=${cancel ? 'cancel' : 'log'}`)
    L.assert(cancel ? placed === 0 : placed === 1, `crystal clicked behind a wall: placed=${placed}, face-sight is ${cancel ? 'cancel' : 'log'}`)
    await L.delay(1100)
    L.assert(flagged('face-sight', cancel ? 'cancelled' : 'flagged') > before, 'no face-sight line in the log')
    // Legal: the same click in the open.
    await L.command(bot, 'fill -1 201 3 1 203 3 minecraft:air')
    await L.command(bot, 'kill @e[type=minecraft:end_crystal]')
    await L.delay(600)
    L.blockPlace(bot, new Vec3(0, 200, 4), 1)
    await L.delay(800)
    const open = await countCrystals()
    L.report('crystal-in-the-open', open === 1, `${open} crystals`)
    L.assert(open === 1, 'a crystal clicked with a clear view was refused')
  })

  // Anchors and beds: an anchor is placed on the floor (clicking a charged one in the overworld blows the bot up);
  // a bed is clicked once placed (a stick in hand, by day: "you can only sleep at night").
  for (const [name, item, key] of [['anchor', 'respawn_anchor', 'anchor-rate'], ['bed', 'stick', 'bed-rate']]) {
    await section(`${name}-rate`, async () => {
      const cancel = L.expectCancel(key)
      await clear(); await survival()
      await L.command(bot, 'time set day')
      if (name === 'bed') {
        await L.command(bot, 'setblock 2 201 0 minecraft:red_bed[part=foot,facing=east]')
        await L.command(bot, 'setblock 3 201 0 minecraft:red_bed[part=head,facing=east]')
      }
      await holdItem(item, 4)
      await L.delay(500)
      const target = name === 'bed' ? new Vec3(2, 201, 0) : new Vec3(2, 200, 0)
      const word = cancel ? 'cancelled' : 'flagged'
      const slow = flagged(key, word)
      for (let i = 0; i < 6; i++) { L.blockPlace(bot, target, 1); await L.delay(150) }
      await L.delay(1200)
      L.report(`legal-${name}`, flagged(key, word) === slow, 'six paced clicks')
      L.assert(flagged(key, word) === slow, `six paced ${name} clicks were flagged`)
      for (let i = 0; i < 40; i++) L.blockPlace(bot, target, 1)
      await L.delay(1500)
      const fired = flagged(key, word) > slow
      L.report(`${name}-burst`, fired, `${key}=${cancel ? 'cancel' : 'log'}`)
      L.assert(fired, `no ${key} line in the log for 40 clicks in a burst`)
      L.assert(bot.entity.position.y > 150, 'the bot died or was moved')
    })
  }

  await section('inventory-rate', async () => {
    const cancel = L.expectCancel('inventory-rate')
    await clear(); await survival()
    await L.command(bot, 'clear @s')
    await L.command(bot, 'give @s minecraft:cobblestone 576')
    await L.waitFor(() => bot.inventory.items().reduce((n, i) => n + (i.name === 'cobblestone' ? i.count : 0), 0) === 576, 5000, 'cobblestone')
    const total = () => bot.inventory.items().reduce((n, i) => n + (i.name === 'cobblestone' ? i.count : 0), 0)
    const click = (slot, mode = 4, button = 0) => bot._client.write('window_click', {
      windowId: 0, stateId: bot.inventory.stateId ?? 0, slot, mouseButton: button, mode, changedSlots: [], cursorItem: empty })
    // Legal: thirty single drops over three seconds.
    const t0 = total()
    for (let i = 0; i < 30; i++) { click(36 + (i % 9)); await L.delay(100) }
    await L.delay(1200)
    const legal = t0 - total()
    L.report('legal-clicks', legal >= 28, `${legal} of 30 drops landed`)
    L.assert(legal >= 28, `thirty paced container clicks landed only ${legal}`)
    const before = flagged('inventory-rate', cancel ? 'cancelled' : 'flagged')
    const t1 = total()
    for (let i = 0; i < 400; i++) click(36 + (i % 9))
    await L.delay(2500)
    const burst = t1 - total()
    // Count by the server's own inventory: the bot's copy may lag the cancelled clicks' resync.
    L.report('click-burst', cancel ? burst < 300 : burst >= 300, `${burst} of 400 drops landed, inventory-rate=${cancel ? 'cancel' : 'log'}`)
    if (cancel) L.assert(burst < 300, `inventory-rate cancel: ${burst} of 400 flood clicks landed`)
    else L.assert(burst >= 300, `inventory-rate log: only ${burst} of 400 flood clicks landed`)
    await L.delay(1100)
    L.assert(flagged('inventory-rate', cancel ? 'cancelled' : 'flagged') > before, 'no inventory-rate line in the log')
  })

  await section('totem-refill', async () => {
    await clear(); await survival()
    await L.command(bot, 'clear @s')
    await L.command(bot, 'gamerule natural_health_regeneration false')
    await L.command(bot, 'item replace entity @s weapon.offhand with minecraft:totem_of_undying 1')
    await L.command(bot, 'give @s minecraft:totem_of_undying 3')
    await L.waitFor(() => bot.inventory.items().find(i => i.name === 'totem_of_undying'), 5000, 'totems')
    const before = L.logLines().filter(l => l.includes(`[anticheat] ${bot.username} totem-refill `)).length
    const swap = () => bot._client.write('window_click', { windowId: 0, stateId: bot.inventory.stateId ?? 0,
      slot: 36 + bot.quickBarSlot, mouseButton: 40, mode: 2, changedSlots: [], cursorItem: empty })
    // Legal: pop, wait, refill the way a person does (a second later).
    await L.command(bot, 'damage @s 25 minecraft:generic')
    await L.delay(1200)
    swap()
    await L.delay(1500)
    const slow = L.logLines().filter(l => l.includes(`[anticheat] ${bot.username} totem-refill `)).length
    L.report('slow-refill-unflagged', slow === before, `${slow - before} lines for a refill a second after the pop`)
    L.assert(slow === before, 'a refill a second after the pop was flagged')
    // Cheat: refill the instant the pop happens: the swaps follow the command by 30, 80 and 130 ms, so one of
    // them lands a tick or two after the totem is spent.
    bot.chat('/damage @s 25 minecraft:generic')
    for (const at of [30, 80, 130]) { await L.delay(at === 30 ? 30 : 50); swap() }
    await L.delay(1500)
    const fast = L.logLines().filter(l => l.includes(`[anticheat] ${bot.username} totem-refill `)).length
    console.log(`INFO totem-refill: ${fast - slow} flag line(s) for an instant refill (flag only, never a cancel)`)
    L.assert(!L.logLines().some(l => l.includes(`${bot.username} totem-refill cancelled`)), 'totem-refill must never cancel')
  })
  await L.finish(bot, failures)
  console.log('PASS L18-RATES')
}, { timeoutMs: 400000 })
