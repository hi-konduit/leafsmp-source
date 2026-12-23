const { connect, runCheck, command, waitFor, delay, Vec3 } = require('../lib')
const { fillBox } = require('./l16-lib')

// Chunk-data ESP (L16): states the eye cannot tell apart are sent alike, so
// chunk age and player activity do not show. The server holds the real
// states (kelp age 17, honey level 3, ...); the viewer must read canonical.
const X0 = 3072, Y = 150, Z0 = 3072 // a dirt platform x/z 3072-3087, y 146-150
runCheck('L16-ESP', async bot => {
  const failures = []
  function verdict(name, ok, detail = '') {
    console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` ${detail}` : ''}`)
    if (!ok) failures.push(name)
  }
  await command(bot, 'gamemode creative @s')
  await command(bot, `tp @s ${X0 + 8} ${Y + 3} ${Z0 + 8}`)
  await delay(4000)
  await fillBox(bot, [X0, 146, Z0], [X0 + 15, 150, Z0 + 15], 'minecraft:dirt')
  const at = (dx, dy, dz) => new Vec3(X0 + dx, Y + dy, Z0 + dz)
  const set = (v, s) => command(bot, `setblock ${v.x} ${v.y} ${v.z} ${s}`)
  const kelp = at(2, 1, 2), vines = at(4, 1, 4), hive = at(6, 1, 6), hiveFull = at(8, 1, 8)
  const bush = at(10, 1, 10), bushRipe = at(12, 1, 12)
  const buried = at(5, -2, 5), buriedY = at(7, -2, 5), shown = at(9, 0, 9)
  // Kelp in water on the platform; vines hanging from a stone block.
  await set(at(2, 0, 2), 'minecraft:water')
  await set(at(2, 1, 2), 'minecraft:water')
  await set(kelp, 'minecraft:kelp[age=17]')
  await set(at(4, 2, 4), 'minecraft:stone')
  await set(vines, 'minecraft:cave_vines[age=9,berries=true]')
  await set(hive, 'minecraft:beehive[facing=north,honey_level=3]')
  await set(hiveFull, 'minecraft:beehive[facing=north,honey_level=5]')
  await set(bush, 'minecraft:sweet_berry_bush[age=0]')
  await set(bushRipe, 'minecraft:sweet_berry_bush[age=3]')
  await set(buried, 'minecraft:deepslate[axis=x]')
  await set(buriedY, 'minecraft:deepslate[axis=z]')
  await set(shown, 'minecraft:deepslate[axis=z]')
  await delay(1000)

  const viewer = await connect(() => {}, 'L16Esp')
  const prop = (v, k) => viewer.blockAt(v)?.getProperties?.()[k]
  try {
    await command(bot, `tp L16Esp ${X0 + 8}.5 ${Y + 1} ${Z0 + 7}.5`)
    await waitFor(() => viewer.blockAt(kelp) !== null, 15000, 'chunks')
    await delay(2500)
    verdict('kelp is kelp', viewer.blockAt(kelp)?.name === 'kelp', `(${viewer.blockAt(kelp)?.name})`)
    verdict('kelp age is canonical', Number(prop(kelp, 'age')) === 0, `(age ${prop(kelp, 'age')})`)
    verdict('vines keep their berries', String(prop(vines, 'berries')) === 'true', `(${prop(vines, 'berries')})`)
    verdict('vines age is canonical', Number(prop(vines, 'age')) === 0, `(age ${prop(vines, 'age')})`)
    verdict('half-full hive reads empty', Number(prop(hive, 'honey_level')) === 0, `(${prop(hive, 'honey_level')})`)
    verdict('hive keeps its facing', String(prop(hive, 'facing')) === 'north', `(${prop(hive, 'facing')})`)
    verdict('full hive keeps honey', Number(prop(hiveFull, 'honey_level')) === 5, `(${prop(hiveFull, 'honey_level')})`)
    verdict('planted bush reads age 1', Number(prop(bush, 'age')) === 1, `(${prop(bush, 'age')})`)
    verdict('ripe bush stays ripe', Number(prop(bushRipe, 'age')) === 3, `(${prop(bushRipe, 'age')})`)
    verdict('buried deepslate has the natural axis', String(prop(buried, 'axis')) === 'y', `(${prop(buried, 'axis')})`)
    verdict('buried deepslate z has the natural axis', String(prop(buriedY, 'axis')) === 'y', `(${prop(buriedY, 'axis')})`)
    verdict('exposed deepslate shows its axis', String(prop(shown, 'axis')) === 'z', `(${prop(shown, 'axis')})`)
    // A change that exposes the buried block reveals its real axis.
    await set(at(5, -1, 5), 'minecraft:air')
    await waitFor(() => String(prop(buried, 'axis')) === 'x', 5000, 'axis revealed').then(() => verdict('deepslate exposed by digging shows its axis', true), () => verdict('deepslate exposed by digging shows its axis', false, `(${prop(buried, 'axis')})`))
  } finally {
    viewer.end()
    await fillBox(bot, [X0, 146, Z0], [X0 + 15, 153, Z0 + 15], 'minecraft:air')
  }
  if (failures.length) throw new Error(failures.join('; '))
}, { timeoutMs: 120000 })
