const { connect, runCheck, command, waitFor, delay, Vec3 } = require('../lib')

runCheck('L15-ENTITY-CULL', async bot => {
  const messages = []
  bot.on('messagestr', text => messages.push(text))
  const failures = []
  async function expect(name, fn, timeout = 8000) {
    try { await waitFor(fn, timeout, name); console.log(`PASS ${name}`) }
    catch { failures.push(name); console.log(`FAIL ${name}`) }
  }
  async function absent(name, fn) {
    await delay(2500)
    if (fn()) { failures.push(name); console.log(`FAIL ${name}`) }
    else console.log(`PASS ${name}`)
  }
  const at = { x: 964, y: 201, z: 965 }
  await command(bot, 'gamemode creative @s')
  await command(bot, 'time set midnight')
  await command(bot, 'gamerule spawn_mobs false')
  for (const tag of ['l15z', 'l15item', 'l15stand', 'l15frame']) await command(bot, `kill @e[tag=${tag}]`)
  await command(bot, 'tp @s 960.5 206 965.5')
  await delay(2000)
  await command(bot, 'fill 950 200 955 970 200 1000 minecraft:stone')
  await command(bot, 'fill 960 201 954 960 206 976 minecraft:stone')
  await command(bot, 'fill 963 201 963 966 204 970 minecraft:air')
  await command(bot, 'setblock 966 202 969 minecraft:stone')
  const viewer = await connect(() => {}, 'L15Viewer')
  const byName = name => Object.values(viewer.entities).find(e => e.name === name && e.position?.x > 960 && e.position?.x < 970 && e.position?.z > 960 && e.position?.z < 972)
  try {
    await command(bot, 'tp L15Viewer 956.5 201 965.5')
    await waitFor(() => viewer.blockAt(new Vec3(964, 200, 965))?.name === 'stone', 15000, 'viewer received target chunk')
    await delay(1200)
    await command(bot, `summon minecraft:zombie ${at.x}.5 ${at.y} ${at.z}.5 {NoAI:1b,PersistenceRequired:1b,Tags:["l15z"]}`)
    await command(bot, 'summon minecraft:item 964.5 202 967.5 {NoGravity:1b,Tags:["l15item"],Item:{id:"minecraft:diamond",count:1}}')
    await command(bot, 'summon minecraft:armor_stand 964.5 201 968.5 {NoGravity:1b,Tags:["l15stand"]}')
    await command(bot, 'summon minecraft:item_frame 965 202 969 {Facing:4b,Tags:["l15frame"],Item:{id:"minecraft:diamond",count:1}}')
    for (const [type, label, tag] of [['zombie','ZOMBIE','l15z'], ['item','ITEM','l15item'], ['armor_stand','STAND','l15stand'], ['item_frame','FRAME','l15frame']]) {
      await command(bot, `execute if entity @e[type=minecraft:${type},tag=${tag},x=964,y=201,z=967,distance=..8] run say L15-SERVER-${label}`)
      await expect(`server has ${type}`, () => messages.some(m => m.includes(`L15-SERVER-${label}`)))
      await absent(`${type} behind wall has no spawn`, () => byName(type))
    }
    await viewer.lookAt(viewer.entity.position.offset(0, 0, 30), true)
    viewer.setControlState('forward', true)
    try {
      await waitFor(() => viewer.entity.position.z > 990, 30000, 'walk around the wall')
      await expect('zombie appears after walking into view', () => byName('zombie'))
    } finally { viewer.setControlState('forward', false) }
    await command(bot, 'tp L15Viewer 963 201 965.5')
    await expect('zombie in reach', () => byName('zombie'))
    let hurt = false
    viewer.on('entityHurt', entity => { if (entity.id === byName('zombie')?.id) hurt = true })
    const zombie = byName('zombie')
    if (zombie) viewer.attack(zombie)
    await expect('attack produces a zombie hurt event', () => hurt)
    await command(bot, 'execute if entity @e[type=minecraft:zombie,tag=l15z,x=964,y=201,z=965,distance=..5,nbt={Health:19.0f}] run say L15-DAMAGE-CONFIRMED')
    await expect('server confirms zombie health decreased', () => messages.some(m => m.includes('L15-DAMAGE-CONFIRMED')))
  } finally {
    viewer.end()
    await command(bot, 'gamerule spawn_mobs true')
  }
  if (failures.length) throw new Error(failures.join('; '))
})
