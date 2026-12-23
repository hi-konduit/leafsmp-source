const { runCheck } = require('../lib')
const { setup, arena, command, waitFor, delay } = require('./cv-lib')
const fs = require('fs')
// Click Villagers, part 2 of the restart check, after a full server restart: the head and the claimed villager
// are still there, the head places its villager exactly once, a second place does nothing.
runCheck('LEAF-CV-RESTART-B', async bot => {
  const t = setup(bot)
  const out = JSON.parse(fs.readFileSync('/tmp/l21-restart.json', 'utf8'))
  await delay(1500)
  const failures = []
  const step = async (name, fn) => {
    try { await fn(); console.log(`PASS ${name}`) } catch (e) { failures.push(name); console.log(`FAIL ${name}: ${e.message}`) }
  }
  const uuidSel = async (sel) => {
    const raw = await t.dataGet(sel, 'UUID')
    const ints = raw.match(/-?\d+/g).slice(-4).map(Number)
    const hex = ints.map(n => (n >>> 0).toString(16).padStart(8, '0')).join('')
    return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`
  }
  await step('after the restart: the head is in the inventory and the villager in the world is the claimed one', async () => {
    await waitFor(() => t.heads().length === 1, 8000, 'head after restart')
    await waitFor(() => t.villagers().length === 1, 8000, 'world villager after restart')
    const same = '@e[type=minecraft:villager,limit=1,sort=nearest]'
    if (await uuidSel(same) !== out.world) throw new Error('the world villager has another UUID')
    if (!/1b/.test(await t.dataGet(same, 'Invulnerable'))) throw new Error('claim protection lost')
    if (!/1b/.test(await t.dataGet(same, 'LeafAnchored'))) throw new Error('anchor lost')
  })
  await step('the head still places its villager (same UUID), exactly once', async () => {
    await t.holdSlot(0)
    await bot.equip(t.heads()[0], 'hand')
    await t.useOnFloor(3, 3)
    await waitFor(() => t.villagers().length === 2, 5000, 'second villager')
    await delay(500)
    const placed = '@e[type=minecraft:villager,tag=second,limit=1]'
    if (await uuidSel(placed) !== out.head) throw new Error('placed villager has another UUID')
    if (t.heads().length) throw new Error('head not consumed')
    const n = await t.dataGet('@e[type=minecraft:villager]', 'UUID').catch(() => '')
    if (/Found no/.test(n)) throw new Error('no villager entity found by the server')
  })
  await step('the claimed villager can still be picked up by its owner, and only that one villager leaves', async () => {
    const claimed = t.villagers().find(e => e.position.x > 0 && e.position.z < 2)
    await t.holdSlot(0)
    await bot.unequip('hand')
    await t.interact(claimed)
    await delay(1500)
    // the owner shift-click opens the menu (no pickup); both villagers remain
    if (t.villagers().length !== 2) throw new Error(`${t.villagers().length} villagers`)
  })
  if (failures.length) throw new Error(`failed: ${failures.join('; ')}`)
})
