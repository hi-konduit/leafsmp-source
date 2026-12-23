const { runCheck } = require('../lib')
const L = require('./l18-lib')

// Leaf L18 use durations. The server counts how long an item has been in use; a client cannot shorten that by
// spamming use or release packets (FastUse, FastBow style).
//  * golden apple: 40 use packets in 400 ms and a release at 300 ms eat nothing; held for 2 s it is eaten
//  * bow: released after 100 ms it shoots no arrow; drawn for 1.2 s it does
//  * crossbow: released after 300 ms it is not loaded (a second use shoots nothing); drawn for 1.6 s it is
runCheck('L18-USE', async bot => {
  await L.arena(bot)
  const { section, failures } = L.makeSections(bot)
  console.log('modes', JSON.stringify(L.modes()))
  const arrows = () => Object.values(bot.entities).filter(e => /arrow/.test(e.name ?? '')).length
  const apples = () => bot.inventory.items().reduce((n, i) => n + (i.name === 'golden_apple' ? i.count : 0), 0)
  const hold = async (item, count = 1) => {
    await L.command(bot, 'clear @s')
    await L.command(bot, `give @s minecraft:${item} ${count}`)
    const stack = await L.waitFor(() => bot.inventory.items().find(i => i.name === item), 5000, `${item} not received`)
    bot.setQuickBarSlot(stack.slot - 36)
    await L.delay(400)
  }
  const use = () => bot._client.write('use_item', { hand: 0, sequence: 0, rotation: { x: bot.entity.yaw, y: bot.entity.pitch } })
  const release = () => bot._client.write('block_dig', { status: 5, location: { x: 0, y: 0, z: 0 }, face: 0, sequence: 0 })
  await L.command(bot, 'gamemode survival @s')
  await L.delay(400)
  await bot.look(0, -0.1, true)

  await section('golden-apple', async () => {
    await hold('golden_apple', 3)
    for (let i = 0; i < 40; i++) { use(); await L.delay(10) }
    release()
    await L.delay(900)
    L.report('apple-spam', apples() === 3, `${apples()} of 3 apples left`)
    L.assert(apples() === 3, `40 use packets and a release ate an apple (${apples()} of 3 left)`)
    use()
    await L.delay(300)
    release()
    await L.delay(900)
    L.report('apple-early-release', apples() === 3, `${apples()} of 3 apples left`)
    L.assert(apples() === 3, `an apple released at 300 ms was eaten (${apples()} of 3 left)`)
    use()
    await L.delay(2200)
    await L.waitFor(() => apples() === 2, 3000, 'a full meal did not eat the apple')
    L.report('apple-full-meal', apples() === 2, `${apples()} of 3 apples left`)
  })

  await section('bow', async () => {
    await hold('bow')
    await L.command(bot, 'give @s minecraft:arrow 16')
    await L.delay(400)
    await L.command(bot, 'kill @e[type=minecraft:arrow]')
    await L.delay(300)
    use(); await L.delay(100); release()
    await L.delay(700)
    const quick = arrows()
    L.report('bow-quick-release', quick === 0, `${quick} arrows`)
    L.assert(quick === 0, `a bow released after 100 ms shot ${quick} arrow(s)`)
    await L.delay(500)
    use(); await L.delay(1200); release()
    await L.delay(500)
    const full = arrows()
    L.report('bow-full-draw', full >= 1, `${full} arrows`)
    L.assert(full >= 1, 'a bow drawn for 1.2 s shot no arrow')
  })

  await section('crossbow', async () => {
    await hold('crossbow')
    await L.command(bot, 'give @s minecraft:arrow 16')
    await L.delay(400)
    await L.command(bot, 'kill @e[type=minecraft:arrow]')
    await L.delay(300)
    use(); await L.delay(300); release()
    await L.delay(400)
    use(); await L.delay(300); release()
    await L.delay(500)
    const early = arrows()
    L.report('crossbow-quick-charge', early === 0, `${early} arrows`)
    L.assert(early === 0, `a crossbow charged for 300 ms shot ${early} arrow(s)`)
    use(); await L.delay(1700); release()
    await L.delay(500)
    use()
    await L.delay(800)
    const loaded = arrows()
    L.report('crossbow-full-charge', loaded >= 1, `${loaded} arrows`)
    L.assert(loaded >= 1, 'a crossbow charged for 1.7 s did not fire')
  })
  await L.finish(bot, failures)
  console.log('PASS L18-USE')
}, { timeoutMs: 200000 })
