const fs = require('node:fs')
const path = require('node:path')
const { Vec3 } = require('vec3')
const { runCheck, arena, command, waitFor, delay } = require('../lib')
const { layout } = require('../slot')

runCheck('LEAF-MOD-INVENTORY', async bot => {
  const eventsFile = path.join(layout().dir, 'logs/LEAF-MOD-INVENTORY.events.jsonl')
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
  await command(bot, 'clear @s')
  await waitFor(() => bot.inventory.items().length === 0, 5000, 'clear inventory')

  // 1. set-slot on hotbar with custom name, lore, and custom_data
  await command(bot, 'inv set 0 minecraft:diamond_sword 1 Excalibur Legend_Blade|Sharp {leaf_gem:"ruby",tier:2}')
  await expect('set-slot hotbar updates client inventory', () => bot.inventory.slots[36]?.name === 'diamond_sword' && bot.inventory.slots[36]?.count === 1)

  // 2. get-slot on hotbar reads item, count, custom_name, lore, custom_data
  await command(bot, 'inv get 0')
  await expect('get-slot hotbar returns stack with custom components', () => has('inv get slot=0 item=minecraft:diamond_sword count=1 name=Excalibur lore=Legend_Blade|Sharp') && messages().some(s => s.includes('leaf_gem') && s.includes('ruby')))

  // 3. set-slot offhand with custom components
  await command(bot, 'inv set offhand minecraft:shield 1 Defender Shield_Lore {durability:100}')
  await expect('set-slot offhand updates client offhand', () => bot.inventory.slots[45]?.name === 'shield')

  // 4. get-slot offhand reads custom name, lore, and custom_data
  await command(bot, 'inv get offhand')
  await expect('get-slot offhand returns custom components', () => has('inv get slot=offhand item=minecraft:shield count=1 name=Defender lore=Shield_Lore') && messages().some(s => s.includes('durability:100')))

  // 5. set-slot cursor and get-slot cursor
  await command(bot, 'inv set cursor minecraft:golden_apple 4 Gold_Apple - {tier:1}')
  await command(bot, 'inv get cursor')
  await expect('set-slot and get-slot cursor', () => has('inv get slot=cursor item=minecraft:golden_apple count=4 name=Gold_Apple') && messages().some(s => s.includes('tier:1')))

  // 6. take-item partial count
  await command(bot, 'inv set 1 minecraft:apple 10 - - -')
  await waitFor(() => bot.inventory.slots[37]?.name === 'apple' && bot.inventory.slots[37]?.count === 10, 5000, 'set apples')
  await command(bot, 'inv take 1 4')
  await expect('take-item reduces slot count', () => has('inv take slot=1 item=minecraft:apple count=4') && bot.inventory.slots[37]?.count === 6)

  // 7. take-item remainder to clear slot
  await command(bot, 'inv take 1 6')
  await expect('take-item clears slot when empty', () => has('inv take slot=1 item=minecraft:apple count=6') && !bot.inventory.slots[37])

  // 8. give-item adds to inventory
  await command(bot, 'inv give minecraft:iron_ingot 5 Iron_Bar - {metal:1}')
  await expect('give-item adds item to player inventory', () => bot.inventory.items().some(i => i.name === 'iron_ingot' && i.count === 5))

  // 9. drop-item spawns entity in world
  await command(bot, 'inv drop minecraft:overworld 0.5 202.0 0.5 minecraft:emerald 3')
  await expect('drop-item spawns item entity at position', () => has('inv drop ok=true') && (
    Object.values(bot.entities).some(e => e.name === 'item' && e.position.distanceTo(new Vec3(0.5, 202, 0.5)) <= 5) ||
    bot.inventory.items().some(i => i.name === 'emerald') // picked up
  ))

  // Cleanup
  await command(bot, 'inv set offhand - - - - -')
  await command(bot, 'clear @s')
  if (failures.length) throw new Error(failures.join('; '))
})
