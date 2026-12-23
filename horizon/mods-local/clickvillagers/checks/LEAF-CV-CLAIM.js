const { runCheck, connect } = require('../lib')
const { setup, arena, command, waitFor, delay } = require('./cv-lib')
// Click Villagers step 4: shears anchor, a shovel claims, the owner's menu works, others cannot
// pick up, anchor or take a claimed villager, and the trading modes are enforced.
runCheck('LEAF-CV-CLAIM', async bot => {
  const t = setup(bot)
  let other, t2
  await arena(bot)
  await command(bot, 'kill @e[type=minecraft:villager]')
  await command(bot, 'clear @s')
  await command(bot, 'gamemode survival @s')
  const failures = []
  const step = async (name, fn) => {
    try { await fn(); console.log(`PASS ${name}`) } catch (e) { failures.push(name); console.log(`FAIL ${name}: ${e.message}`) }
  }
  const same = '@e[type=minecraft:villager,limit=1,sort=nearest]'
  async function uuidOf() {
    const raw = await t.dataGet(same, 'UUID')
    const ints = raw.match(/-?\d+/g).slice(-4).map(Number)
    const hex = ints.map(n => (n >>> 0).toString(16).padStart(8, '0')).join('')
    return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`
  }
  async function give(b, item) {
    await command(bot, `give ${b.username} minecraft:${item}`)
    await waitFor(() => b.inventory.items().some(i => i.name === item), 5000, item)
    await b.equip(b.inventory.items().find(i => i.name === item), 'hand')
  }
  let v, id
  await step('shears anchor and release the villager', async () => {
    v = await t.summonLibrarian()
    await give(bot, 'shears')
    await t.interact(v)
    await delay(600)
    if (!/1b/.test(await t.dataGet(same, 'LeafAnchored'))) throw new Error('not anchored')
    await delay(500)
    await t.interact(v)
    await delay(600)
    if (/1b/.test(await t.dataGet(same, 'LeafAnchored'))) throw new Error('not released')
  })
  await step('an anchored villager still falls (it is not frozen in the air)', async () => {
    await give(bot, 'shears')
    await t.interact(v)
    await delay(500)
    await command(bot, `tp ${same} 2.5 205 0.5`)
    await delay(1500)
    const pos = await t.dataGet(same, 'Pos')
    const y = Number(/\[([-\d.]+)d, ([-\d.]+)d/.exec(pos)?.[2])
    if (!(y < 204)) throw new Error(`still at y=${y}: ${pos}`)
    // pushed: a velocity moves it
    await command(bot, `data merge entity ${same} {Motion:[0.4d,0.0d,0.0d]}`)
    await delay(1200)
    const moved = await t.dataGet(same, 'Pos')
    const x = Number(/\[([-\d.]+)d/.exec(moved)?.[1])
    if (!(x > 3.2)) throw new Error(`not pushed: ${moved}`)
    await command(bot, `tp ${same} 2.5 201 0.5`)
    await delay(600)
    // stays anchored: a walking villager leaves the arena before the later steps
  })
  await step('a shovel claims: owner set, protected, a plain right-click still trades', async () => {
    await give(bot, 'iron_shovel')
    v = t.villagers()[0]
    await t.interact(v)
    await delay(800)
    id = await uuidOf()
    if (!/1b/.test(await t.dataGet(same, 'Invulnerable'))) throw new Error('not protected')
    await bot.unequip('hand')
    await t.interact(v, { sneaking: false })
    await waitFor(() => bot.currentWindow, 5000, 'owner trade window')
    bot.closeWindow(bot.currentWindow)
  })
  await step('the owner shift-click opens the dialog menu', async () => {
    let dialog = false
    const listener = (data, meta) => { if (/dialog/.test(meta.name)) dialog = true }
    bot._client.on('packet', listener)
    await t.interact(t.villagers()[0])
    await waitFor(() => dialog, 5000, 'dialog packet')
    bot._client.removeListener('packet', listener)
  })
  other = await connect(() => {}, 'LeafGuest')
  t2 = setup(other)
  await command(bot, 'tp LeafGuest 0.5 201 0.5')
  await command(bot, 'gamemode survival LeafGuest')
  await delay(800)
  await step('another player cannot pick up, anchor or claim it', async () => {
    const guestView = t2.villagers()[0]
    if (!guestView) throw new Error('guest does not see the villager')
    await t2.interact(guestView)
    await delay(800)
    if (t2.heads().length) throw new Error('guest got a head')
    await command(bot, 'give LeafGuest minecraft:shears')
    await waitFor(() => other.inventory.items().some(i => i.name === 'shears'), 5000, 'shears')
    await other.equip(other.inventory.items().find(i => i.name === 'shears'), 'hand')
    await t2.interact(guestView)
    await delay(600)
    // it was anchored before: the guest's shears must not release it
    if (!/1b/.test(await t.dataGet(same, 'LeafAnchored'))) throw new Error('guest released the anchor')
    if (t.villagers().length !== 1) throw new Error('villager count changed')
  })
  await step('trading closed: only the owner trades; partners mode lets a partner in', async () => {
    await command(bot, `cv trade ${id} closed`)
    await delay(500)
    await other.unequip('hand')
    const gv = t2.villagers()[0]
    await t2.interact(gv, { sneaking: false })
    await delay(1200)
    if (other.currentWindow) throw new Error('guest traded with a closed villager')
    const mark = t.mark()
    await t.interact(t.villagers()[0], { sneaking: false })
    await waitFor(() => bot.currentWindow, 5000, 'owner trades when closed').catch(e => {
      throw new Error(`${e.message}; ${t.where()}; chat: ${t.lines.slice(mark).join(' | ')}`)
    })
    bot.closeWindow(bot.currentWindow)
    await command(bot, `cv partner ${id} remove LeafGuest`) // the slot keeps partners between runs
    await command(bot, `cv trade ${id} partners`)
    await delay(400)
    await t2.interact(gv, { sneaking: false })
    await delay(1000)
    if (other.currentWindow) throw new Error('guest traded in partners mode without being a partner')
    await command(bot, `cv partner ${id} add LeafGuest`)
    await delay(500)
    await t2.interact(gv, { sneaking: false })
    await waitFor(() => other.currentWindow, 5000, 'partner trades')
    other.closeWindow(other.currentWindow)
  })
  await step('the owner changes the biome type; the villager keeps its UUID, name and trades', async () => {
    await command(bot, `cv biome ${id} savanna`)
    await delay(1200)
    if (t.villagers().length !== 1) throw new Error(`${t.villagers().length} villagers`)
    if (!/savanna/.test(await t.dataGet(same, 'VillagerData'))) throw new Error(`type not changed: ${t.where()} chat: ${t.lines.slice(-5).join(' | ')}`)
    if (id !== await uuidOf()) throw new Error('UUID changed')
    if (!/mending/.test(await t.dataGet(same, 'Offers'))) throw new Error('offers lost')
    if (!/1b/.test(await t.dataGet(same, 'Invulnerable'))) throw new Error('protection lost')
  })
  await step('a non-owner cannot use the owner commands', async () => {
    const from = t2.mark()
    await command(other, `cv pickup ${id}`)
    await delay(1000)
    if (t2.heads().length) throw new Error('guest picked the villager up with the command')
    if (t.villagers().length !== 1) throw new Error('villager count changed')
  })
  await step('unclaim removes protection and ownership', async () => {
    await command(bot, `cv unclaim ${id}`)
    await delay(600)
    if (/1b/.test(await t.dataGet(same, 'Invulnerable'))) throw new Error('still protected')
    await t2.interact(t2.villagers()[0])
    await waitFor(() => t2.heads().length === 1, 5000, 'guest can pick it up after unclaim')
  })
  other.quit()
  if (failures.length) throw new Error(`failed: ${failures.join('; ')}`)
})
