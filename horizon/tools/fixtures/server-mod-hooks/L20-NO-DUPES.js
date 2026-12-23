const { runCheck, connect, command, waitFor, delay, Vec3 } = require('../lib')

// Leaf "no other dupes" audit (docs: NOTES dupe table). Every section builds the classic duplication
// situation and checks that the item/entity totals never grow. A section prints `RESULT <name>: PASS|FAIL`.
//  - end portal and end gateway: a falling item travels once
//  - death: keepInventory off drops exactly what was carried, keepInventory on drops nothing
//  - disconnect with items on the cursor and in the crafting grid
//  - hopper pulling from a chest while a player shift-clicks the same chest
//  - donkey with a chest carried across chunk borders and saved repeatedly
//  - rails, carpet and TNT pushed and pulled by pistons (see L20-PISTON-DUPES.js for the fuzz)
runCheck('L20-NO-DUPES', async bot => {
  const lines = []
  bot.on('messagestr', s => lines.push(s))
  const results = []
  const result = (name, ok, detail) => { results.push([name, ok]); console.log(`RESULT ${name}: ${ok ? 'PASS' : 'FAIL'} ${detail}`) }
  async function reply(cmd, re, ms = 4000) {
    const from = lines.length
    await command(bot, cmd)
    await waitFor(() => lines.slice(from).some(s => re.test(s)), ms, () => `${cmd}: ${re} (got ${lines.slice(from).join(' | ')})`)
    return lines.slice(from).find(s => re.test(s))
  }
  // `execute if entity` reports "Test passed, count: N".
  async function entities(sel, dim = 'minecraft:overworld') {
    const from = lines.length
    await command(bot, `execute in ${dim} if entity ${sel}`)
    await waitFor(() => lines.slice(from).some(s => /Test (passed|failed)/.test(s)), 4000, `count ${sel}`)
    console.log(`  [${sel} in ${dim}] -> ${lines.slice(from).join(' | ')}`)
    const m = lines.slice(from).join(' ').match(/count: (\d+)/i)
    return m ? Number(m[1]) : 0
  }
  async function have(who, item) {
    const s = await reply(`clear ${who} minecraft:${item} 0`, /Found (\d+) matching|No items were found/)
    const m = s.match(/Found (\d+)/)
    return m ? Number(m[1]) : 0
  }
  const seen = () => Object.values(bot.entities).filter(e => e !== bot.entity).map(e => `${e.name}:${e.getDroppedItem?.()?.name ?? ''}:${e.getDroppedItem?.()?.count ?? ''}`).join(',')
  const dropped = (name, near) => Object.values(bot.entities).filter(e => e.name === 'item' && (!near || e.position.distanceTo(near) < 12))
    .map(e => e.getDroppedItem?.()).filter(i => i && i.name === name).reduce((n, i) => n + i.count, 0)
  async function section(name, fn) {
    try { await fn() } catch (e) { result(name, false, `error: ${e.message}`) }
  }

  await command(bot, 'gamemode creative @s')
  await command(bot, 'gamerule spawn_mobs false')
  await command(bot, 'gamerule keep_inventory false')
  await command(bot, 'execute in minecraft:overworld run tp @s 0.5 201 0.5')
  await delay(1500)
  await command(bot, 'fill -8 198 -8 8 210 8 minecraft:air')
  await command(bot, 'fill -8 200 -8 8 200 8 minecraft:stone')
  await command(bot, 'tp @s 0.5 201 0.5')
  await command(bot, 'kill @e[type=minecraft:item]')

  await command(bot, 'spawnpoint @s 0 201 0')
  await section('end portal item', async () => {
    await command(bot, 'setblock 5 201 0 minecraft:end_portal')
    await command(bot, 'summon minecraft:item 5.5 204 0.5 {Item:{id:"minecraft:netherite_scrap",count:5},Tags:["l20end"]}')
    await delay(4000)
    // `execute in` does not scope selectors here, so tell the dimensions apart by position.
    const over = await entities('@e[type=minecraft:item,tag=l20end,x=-20,y=150,z=-20,dx=40,dy=100,dz=40]')
    const end = await entities('@e[type=minecraft:item,tag=l20end,x=60,y=0,z=-60,dx=80,dy=150,dz=120]')
    const all = await entities('@e[type=minecraft:item,tag=l20end]')
    result('end portal item', all <= 1, `${all} stack(s) in total (overworld ${over}, end ${end}); the stack of 5 is never duplicated`)
    await command(bot, 'kill @e[type=minecraft:item,tag=l20end]')
    await command(bot, 'setblock 5 201 0 minecraft:air')
  })
  await section('end gateway item', async () => {
    await command(bot, 'setblock -5 201 0 minecraft:end_gateway{ExactTeleport:1b,exit_portal:[0,120,0]}')
    await command(bot, 'summon minecraft:item -4.5 204 0.5 {Item:{id:"minecraft:netherite_scrap",count:5},Tags:["l20gate"]}')
    await delay(4000)
    const over = await entities('@e[type=minecraft:item,tag=l20gate,x=-20,y=150,z=-20,dx=40,dy=100,dz=40]')
    const end = await entities('@e[type=minecraft:item,tag=l20gate,x=-20,y=100,z=-20,dx=40,dy=40,dz=40]')
    const all = await entities('@e[type=minecraft:item,tag=l20gate]')
    result('end gateway item', all <= 1, `${all} stack(s) in total (near the gateway ${over}, near the exit ${end})`)
    await command(bot, 'kill @e[type=minecraft:item,tag=l20gate]')
    await command(bot, 'setblock -5 201 0 minecraft:air')
    await command(bot, 'tp @s 0.5 201 0.5')
  })

  await section('death', async () => {
    await command(bot, 'gamemode survival @s')
    await command(bot, 'clear @s')
    await command(bot, 'give @s minecraft:netherite_scrap 7')
    await command(bot, 'item replace entity @s weapon.offhand with minecraft:netherite_scrap 3')
    await command(bot, 'item replace entity @s armor.head with minecraft:netherite_helmet')
    await delay(800)
    const carried = await have('@s', 'netherite_scrap')
    const helmetBefore = await have('@s', 'netherite_helmet')
    const spot = bot.entity.position.clone()
    await command(bot, 'kill @s')
    await waitFor(() => bot.isAlive === false || bot.health === 0, 5000, 'died').catch(() => {})
    await delay(2500)
    console.log('  entities after death: ' + seen())
    const drops = dropped('netherite_scrap', spot)
    const helmets = dropped('netherite_helmet', spot)
    await waitFor(() => bot.isAlive, 10000, 'respawned')
    await delay(800)
    const scrapLeft = await have('@s', 'netherite_scrap')
    const helmetLeft = await have('@s', 'netherite_helmet')
    // Conservation is what matters: nothing may exist twice. (The worn helmet staying on is reported, not failed.)
    result('death keep_inventory off', carried === 10 && drops === 10 && scrapLeft === 0 && helmets + helmetLeft <= helmetBefore,
      `carried ${carried} scrap + ${helmetBefore} helmet, dropped ${drops} scrap + ${helmets} helmet, kept ${scrapLeft} scrap + ${helmetLeft} helmet after respawn`)
    await command(bot, 'kill @e[type=minecraft:item]')
    await command(bot, 'gamerule keep_inventory true')
    await command(bot, 'tp @s 0.5 201 0.5')
    await command(bot, 'give @s minecraft:netherite_scrap 7')
    await delay(600)
    const spot2 = bot.entity.position.clone()
    await command(bot, 'kill @s')
    await delay(2500)
    const drops2 = dropped('netherite_scrap', spot2)
    await waitFor(() => bot.isAlive, 10000, 'respawned 2')
    await delay(800)
    const kept = await have('@s', 'netherite_scrap')
    result('death keep_inventory on', drops2 === 0 && kept === 7, `dropped ${drops2}, kept ${kept} of 7`)
    await command(bot, 'gamerule keep_inventory false')
    await command(bot, 'clear @s')
    await command(bot, 'gamemode creative @s')
    await command(bot, 'tp @s 0.5 201 0.5')
  })

  await section('disconnect with cursor and crafting grid', async () => {
    const other = await connect(() => {}, 'DupeBot')
    try {
      await command(bot, 'gamemode survival DupeBot')
      await command(bot, 'tp DupeBot 0.5 201 3.5')
      await command(bot, 'clear DupeBot')
      await command(bot, 'give DupeBot minecraft:netherite_scrap 64')
      await command(bot, 'give DupeBot minecraft:netherite_scrap 64')
      await waitFor(() => other.inventory.items().length >= 2, 4000, 'items arrived')
      const slots = other.inventory.slots.map((it, i) => it && it.name === 'netherite_scrap' ? i : -1).filter(i => i >= 0)
      await other.clickWindow(slots[0], 0, 0) // a stack onto the cursor
      await Promise.race([other.clickWindow(1, 1, 0).catch(() => {}), delay(1500)]) // right-click into crafting grid slot 1
      await delay(500)
    } finally { other.end() }
    await delay(2500)
    const drops = dropped('netherite_scrap')
    const again = await connect(() => {}, 'DupeBot')
    await delay(1500)
    const kept = await have('DupeBot', 'netherite_scrap')
    again.end()
    result('disconnect cursor/crafting', kept + drops === 128, `128 given, back in inventory ${kept}, dropped on the ground ${drops}`)
    await command(bot, 'kill @e[type=minecraft:item]')
    await command(bot, 'clear DupeBot')
  })

  await section('hopper vs. open chest', async () => {
    await command(bot, 'tp @s 4.5 201 6.5')
    await command(bot, 'setblock 4 202 4 minecraft:chest')
    await command(bot, 'setblock 4 201 4 minecraft:hopper[facing=down]')
    await command(bot, 'setblock 4 200 4 minecraft:chest')
    await command(bot, 'item replace block 4 202 4 container.0 with minecraft:netherite_scrap 64')
    await command(bot, 'item replace block 4 202 4 container.1 with minecraft:netherite_scrap 64')
    await command(bot, 'clear @s')
    await command(bot, 'gamemode survival @s')
    await delay(500)
    const chest = await bot.openContainer(bot.blockAt(new Vec3(4, 202, 4)))
    const t0 = Date.now()
    while (Date.now() - t0 < 6000) {
      for (const slot of [0, 1]) { try { await bot.clickWindow(slot, 0, 1) } catch {} }
      await delay(40)
    }
    chest.close()
    await delay(1000)
    const mine = await have('@s', 'netherite_scrap')
    const sum = async (x, y, z) => {
      const s = await reply(`data get block ${x} ${y} ${z} Items`, /block data|has no|Found no/)
      let n = 0
      for (const m of s.matchAll(/count: (\d+), Slot: \d+b, id: "minecraft:netherite_scrap"/g)) n += Number(m[1])
      return n
    }
    const upper = await sum(4, 202, 4), hopper = await sum(4, 201, 4), lower = await sum(4, 200, 4)
    result('hopper vs. open chest', mine + upper + hopper + lower === 128, `128 in, player ${mine} + chest ${upper} + hopper ${hopper} + lower chest ${lower}`)
    await command(bot, 'gamemode creative @s')
    await command(bot, 'clear @s')
    await command(bot, 'fill 4 199 4 4 202 4 minecraft:air')
    await command(bot, 'kill @e[type=minecraft:item]')
    await command(bot, 'tp @s 0.5 201 0.5')
  })

  await section('donkey chest', async () => {
    await command(bot, 'summon minecraft:donkey 14.5 201 -4.5 {NoAI:1b,Tame:1b,ChestedHorse:1b,Tags:["l20d"],Items:[{Slot:2b,id:"minecraft:netherite_scrap",count:5},{Slot:3b,id:"minecraft:netherite_scrap",count:6}]}')
    await delay(800)
    for (let i = 0; i < 12; i++) {
      await command(bot, `tp @e[tag=l20d] ${i % 2 ? 14.5 : 17.5} 201 -4.5`)
      if (i % 3 === 0) await command(bot, 'save-all flush')
      await delay(200)
    }
    console.log('  entities seen: ' + seen())
    const donkeys = await entities('@e[tag=l20d]')
    await command(bot, 'tp @e[tag=l20d] 0.5 201 3.5')
    await delay(500)
    await command(bot, 'kill @e[tag=l20d]')
    await delay(1500)
    const scrap = dropped('netherite_scrap')
    const chests = dropped('chest')
    result('donkey chest', donkeys === 1 && scrap === 11 && chests === 1, `donkeys ${donkeys}, dropped scrap ${scrap} of 11, chests ${chests}`)
    await command(bot, 'kill @e[type=minecraft:item]')
  })

  const failed = results.filter(r => !r[1]).map(r => r[0])
  console.log(`SUMMARY ${results.length - failed.length}/${results.length} sections pass`)
  if (failed.length) throw new Error(`dupe audit failures: ${failed.join(', ')}`)
})
