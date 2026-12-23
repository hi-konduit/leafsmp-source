const { runCheck, arena, command, waitFor, delay, Vec3 } = require('../lib')
// Mod API level 11 (entity interaction hook, mob data, remove/spawn mob, NoAI, give-stack, item use
// on a block, hopper pickup), driven through the server_hooks fixture's /mobs command.
runCheck('LEAF-MOD-MOBS', async bot => {
  const lines = []
  bot.on('messagestr', text => lines.push(text))
  const seen = (re, from = 0) => lines.slice(from).find(l => re.test(l))
  const expectLine = async (re, from, reason) => waitFor(() => seen(re, from), 6000, reason).then(() => seen(re, from))
  const mark = () => lines.length
  const villagers = () => Object.values(bot.entities).filter(e => e.name === 'villager')
  async function dataGet(path) {
    const from = mark()
    await command(bot, `data get entity @e[type=minecraft:villager,limit=1,sort=nearest] ${path}`)
    const line = await expectLine(/(entity data|has the following|no entity was found|Found no)/i, from, `data get ${path}`)
    return line
  }
  async function sneakUse(entity, hand = 0, sneaking = true) {
    await bot.lookAt(entity.position.offset(0, 1, 0), true)
    bot._client.write('look', { yaw: 180 - bot.entity.yaw * 180 / Math.PI, pitch: -bot.entity.pitch * 180 / Math.PI,
      flags: { onGround: bot.entity.onGround, hasHorizontalCollision: false } })
    bot._client.write('use_entity', { target: entity.id, mouse: 2, sneaking, hand, x: 0, y: 1, z: 0, location: new Vec3(0, 1, 0) })
  }
  await arena(bot)
  await command(bot, 'gamemode creative @s')
  await command(bot, 'kill @e[type=minecraft:villager]')
  await command(bot, 'clear @s')
  await command(bot, 'summon minecraft:villager 2.5 201 0.5 {NoAI:0b,CustomName:\'"Api Test"\',VillagerData:{profession:"minecraft:librarian",level:3,type:"minecraft:desert"},Xp:55,Offers:{Recipes:[{buy:{id:"minecraft:emerald",count:5},sell:{id:"minecraft:enchanted_book",count:1,components:{"minecraft:stored_enchantments":{"minecraft:mending":1}}},maxUses:12}]}}')
  const v = await waitFor(() => villagers()[0], 6000, 'villager not observed')
  const failures = []
  const step = async (name, fn) => {
    try { await fn(); console.log(`PASS ${name}`) } catch (e) { failures.push(name); console.log(`FAIL ${name}: ${e.message}`) }
  }

  await step('entity-interacted gives the mob, hand, sneak flag, held stack and saved data', async () => {
    await command(bot, 'mobs mode log')
    const from = mark()
    await sneakUse(v)
    const line = await expectLine(/mobhook mob=\d+ hand=main sneak=true held=\d+ uuid=[0-9a-f-]{36} data=\d+/, from, 'mobhook line')
    const data = Number(/data=(\d+)/.exec(line)[1])
    if (data < 200) throw new Error(`saved data only ${data} bytes`)
  })
  await step('a plain right-click is seen with sneak=false', async () => {
    const from = mark()
    await sneakUse(v, 0, false)
    await expectLine(/mobhook mob=\d+ hand=main sneak=false/, from, 'plain mobhook line')
    if (bot.currentWindow) bot.closeWindow(bot.currentWindow)
  })
  await step('mobs mode cancel stops the vanilla trade window', async () => {
    await command(bot, 'mobs mode cancel')
    await sneakUse(v, 0, true)
    await delay(800)
    if (bot.currentWindow) throw new Error('window opened')
  })
  await step('remove-mob + spawn-mob keep the villager, its UUID, name and trades; a second remove fails', async () => {
    await command(bot, 'mobs mode log')
    const uuidBefore = await dataGet('UUID')
    await command(bot, 'mobs mode cycle')
    const from = mark()
    await sneakUse(v)
    const line = await expectLine(/mobcycle removed=true again=false spawned=[0-9a-f-]{36}/, from, 'mobcycle line')
    await delay(600)
    const now = villagers()
    if (now.length !== 1) throw new Error(`${now.length} villagers after the cycle`)
    const uuidAfter = await dataGet('UUID')
    if (uuidBefore !== uuidAfter) throw new Error(`UUID changed: ${uuidBefore} -> ${uuidAfter}`)
    const name = await dataGet('CustomName')
    if (!/Api Test/.test(name)) throw new Error(`name lost: ${name}`)
    const vd = await dataGet('VillagerData')
    if (!/desert/.test(vd) || !/librarian/.test(vd)) throw new Error(`villager data lost: ${vd}`)
    const offers = await dataGet('Offers')
    if (!/mending/.test(offers)) throw new Error(`offers lost: ${offers}`)
  })
  await step('set-mob-no-ai sets NoAI', async () => {
    await command(bot, 'mobs mode noai')
    const [target] = villagers()
    const from = mark()
    await sneakUse(target)
    await expectLine(/mobnoai ok=true/, from, 'mobnoai line')
    await delay(400)
    const noai = await dataGet('NoAI')
    if (!/1b/.test(noai)) throw new Error(`NoAI is ${noai}`)
  })
  await step('give-stack gives a valid stack, refuses an invalid one, and remove-mob takes the villager', async () => {
    await command(bot, 'mobs mode head')
    const [target] = villagers()
    const from = mark()
    await sneakUse(target)
    await expectLine(/mobhead given=true bad=false removed=true/, from, 'mobhead line')
    await waitFor(() => bot.inventory.items().some(i => i.name === 'player_head'), 5000, 'head in inventory')
    await delay(600)
    if (villagers().length !== 0) throw new Error('villager still there')
  })
  await step('item-used-on-block sees the stack and cancels the placement', async () => {
    const head = bot.inventory.items().find(i => i.name === 'player_head')
    await bot.equip(head, 'hand')
    const from = mark()
    const ground = bot.blockAt(new Vec3(3, 200, 3))
    await bot.placeBlock(ground, new Vec3(0, 1, 0)).catch(() => {})
    await expectLine(/useblock hand=main at 3,200,3 face=up stack=fixture_head/, from, 'useblock line')
    await delay(500)
    if (bot.blockAt(new Vec3(3, 201, 3))?.name !== 'air') throw new Error(`block placed: ${bot.blockAt(new Vec3(3, 201, 3))?.name}`)
    if (!bot.inventory.items().some(i => i.name === 'player_head')) throw new Error('head consumed')
  })
  await step('hopper-pickup offers a stack and the villager is taken when it fits', async () => {
    await command(bot, 'clear @s')
    await command(bot, 'mobs mode hopper')
    await command(bot, 'setblock 5 201 5 minecraft:hopper[facing=down]')
    await command(bot, 'setblock 5 200 5 minecraft:chest')
    const from = mark()
    await command(bot, 'summon minecraft:villager 5.5 202 5.5 {NoAI:1b,VillagerData:{profession:"minecraft:farmer",level:1,type:"minecraft:plains"}}')
    await expectLine(/hopperhook minecraft:villager mob=\d+ data=\d+ at 5,201,5/, from, 'hopperhook line')
    await delay(1500)
    if (villagers().length !== 0) throw new Error(`${villagers().length} villagers left`)
    const info = await new Promise(resolve => {
      const f = mark()
      command(bot, 'data get block 5 200 5 Items').then(() => waitFor(() => seen(/Items|data/i, f), 4000, 'chest data')).then(() => resolve(seen(/Items|data/i, f)))
    })
    if (!/paper/.test(info) || !/Hopper villager/.test(info)) throw new Error(`chest: ${info}`)
  })
  await step('a hopper holding a full inventory leaves the villager', async () => {
    await command(bot, 'fill 5 202 5 5 205 5 minecraft:air')
    await command(bot, 'item replace block 5 200 5 container.0 with minecraft:stone 64')
    for (let i = 1; i < 27; i++) await command(bot, `item replace block 5 200 5 container.${i} with minecraft:stone 64`)
    await command(bot, 'item replace block 5 201 5 container.0 with minecraft:stone 64')
    for (let i = 1; i < 5; i++) await command(bot, `item replace block 5 201 5 container.${i} with minecraft:dirt 64`)
    await command(bot, 'summon minecraft:villager 5.5 202 5.5 {NoAI:1b}')
    await delay(2500)
    if (villagers().length !== 1) throw new Error(`${villagers().length} villagers with a full hopper`)
  })
  if (failures.length) throw new Error(`failed: ${failures.join('; ')}`)
})
