// Shared helpers for the Click Villagers bot checks.
const { arena, command, waitFor, delay, Vec3 } = require('../lib')

function setup(bot) {
  const lines = []
  bot.on('messagestr', text => lines.push(text))
  // action bar texts (the mod's feedback) as chat-like lines for diagnostics
  bot._client.on('system_chat', p => { if (p.isActionBar || p.type === 1) lines.push('[bar] ' + JSON.stringify(p.content).slice(0, 200)) })
  bot._client.on('action_bar', p => lines.push('[bar] ' + JSON.stringify(p).slice(0, 200)))
  const mark = () => lines.length
  const seen = (re, from = 0) => lines.slice(from).find(l => re.test(l))
  const villagers = () => Object.values(bot.entities).filter(e => e.name === 'villager')
  const heads = () => bot.inventory.items().filter(i => i.name === 'player_head')
  async function expectLine(re, from, reason, ms = 6000) {
    await waitFor(() => seen(re, from), ms, reason)
    return seen(re, from)
  }
  // `data get entity <selector> <path>`: the line the server answers with.
  async function dataGet(selector, path) {
    const from = mark()
    await command(bot, `data get entity ${selector} ${path}`)
    return expectLine(/(entity data|has the following|No entity was found|Found no)/i, from, `data get ${path}`)
  }
  // The L18 combat checks drop an entity click from beyond a player's reach (3 blocks), as a vanilla client
  // cannot send one. The arena spreads entities wider, so stand next to the entity for the click, then go back.
  async function inReach(entity, click) {
    const back = bot.entity.position.clone()
    const near = back.distanceTo(entity.position) <= 2.4
    if (!near) {
      await command(bot, `tp @s ${entity.position.x + 1.5} ${back.y} ${entity.position.z}`)
      await waitFor(() => bot.entity.position.distanceTo(entity.position) < 2.4, 4000, 'moved next to the entity')
      await delay(200)
    }
    await click()
    if (!near) {
      await delay(500)
      await command(bot, `tp @s ${back.x} ${back.y} ${back.z}`)
      await waitFor(() => bot.entity.position.distanceTo(back) < 0.5, 4000, 'moved back')
    }
  }
  async function interact(entity, { sneaking = true, hand = 0 } = {}) {
    await inReach(entity, async () => {
      await bot.lookAt(entity.position.offset(0, 1, 0), true)
      bot._client.write('look', { yaw: 180 - bot.entity.yaw * 180 / Math.PI, pitch: -bot.entity.pitch * 180 / Math.PI,
        flags: { onGround: bot.entity.onGround, hasHorizontalCollision: false } })
      bot._client.write('use_entity', { target: entity.id, mouse: 2, sneaking, hand, x: 0, y: 1, z: 0, location: new Vec3(0, 1, 0) })
    })
  }
  // Right-click the top of the stone floor at x,z with the held item (the head places the villager).
  async function useOnFloor(x, z) {
    const ground = bot.blockAt(new Vec3(x, 200, z))
    bot._client.write('block_place', { location: ground.position, direction: 1, hand: 0,
      cursorX: 0.5, cursorY: 1, cursorZ: 0.5, insideBlock: false, sequence: 1, worldBorderHit: false })
  }
  async function holdSlot(slot) {
    bot.setQuickBarSlot(slot)
    await delay(150)
  }
  async function summonLibrarian(x = 2.5, z = 0.5, extra = '') {
    await command(bot, `summon minecraft:villager ${x} 201 ${z} {CustomName:'"Click Test"',VillagerData:{profession:"minecraft:librarian",level:3,type:"minecraft:desert"},Xp:55,Offers:{Recipes:[{buy:{id:"minecraft:emerald",count:5},sell:{id:"minecraft:enchanted_book",count:1,components:{"minecraft:stored_enchantments":{"minecraft:mending":1}}},maxUses:12},{buy:{id:"minecraft:emerald",count:1},sell:{id:"minecraft:paper",count:24}}]}${extra}}`)
    return waitFor(() => villagers().find(v => Math.abs(v.position.x - x) < 1.5 && Math.abs(v.position.z - z) < 1.5), 6000, 'villager not observed')
  }
  const where = () => `bot=${bot.entity.position} villagers=${villagers().map(v => v.position.toString()).join(';')}`
  return { where, lines, mark, seen, villagers, heads, expectLine, dataGet, interact, inReach, useOnFloor, holdSlot, summonLibrarian }
}
module.exports = { setup, arena, command, waitFor, delay, Vec3 }
