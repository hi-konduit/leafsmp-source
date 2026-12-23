const { connect, runCheck, command, waitFor, delay, Vec3 } = require('../lib')

runCheck('L15-BLOCK-ENTITY-CULL', async bot => {
  const messages = []
  bot.on('messagestr', text => messages.push(text))
  const failures = []
  async function expect(name, fn, timeout = 8000) {
    try { await waitFor(fn, timeout, name); console.log(`PASS ${name}`) }
    catch { failures.push(name); console.log(`FAIL ${name}`) }
  }
  await command(bot, 'gamemode creative @s')
  await command(bot, 'tp @s 984.5 210 985.5')
  await delay(2000)
  await command(bot, 'fill 981 199 982 987 207 988 minecraft:stone')
  await command(bot, 'setblock 984 201 985 minecraft:chest{Items:[{Slot:0b,id:"minecraft:diamond",count:3}]}')
  await command(bot, 'setblock 984 201 987 minecraft:barrel{Items:[{Slot:0b,id:"minecraft:emerald",count:2}]}')
  // Keep the viewer at interaction height without exposing the enclosed barrel.
  await command(bot, 'setblock 980 200 987 minecraft:stone')
  await command(bot, 'setblock 984 204 985 minecraft:oak_sign{front_text:{messages:["L15SECRET","","",""]}}')
  await command(bot, 'execute if data block 984 204 985 front_text.messages run say L15-SIGN-EXISTS')
  await expect('server has sign data', () => messages.some(m => m.includes('L15-SIGN-EXISTS')))
  const viewer = await connect(() => {}, 'L15BlockViewer')
  const chest = new Vec3(984, 201, 985)
  const sign = new Vec3(984, 204, 985)
  const barrel = new Vec3(984, 201, 987)
  const signTag = () => JSON.stringify(viewer.blockAt(sign)?.entity ?? null)
  try {
    await command(bot, 'tp L15BlockViewer 979.5 204 985.5')
    // L22: an enclosed chest is hidden like an ore (sent as the stone around it); the sign is not.
    await expect('viewer received the enclosed sign and the chest as stone', () => viewer.blockAt(sign)?.name === 'oak_sign' && viewer.blockAt(chest)?.name === 'stone')
    await delay(1000)
    if (signTag().includes('L15SECRET')) { failures.push('enclosed sign text leaked'); console.log('FAIL enclosed sign text leaked') }
    else console.log('PASS enclosed sign text withheld')
    const chestTag = JSON.stringify(viewer.blockAt(chest)?.entity ?? null)
    if (chestTag.includes('diamond')) { failures.push('enclosed chest inventory leaked'); console.log('FAIL enclosed chest inventory leaked') }
    else console.log('PASS enclosed chest inventory not in chunk tag')
    await command(bot, 'tp L15BlockViewer 980.5 201 987.5')
    await waitFor(() => viewer.entity.position.distanceTo(new Vec3(980.5, 201, 987.5)) < 0.5, 8000, 'viewer teleport to barrel')
    await delay(500)
    await expect('viewer received enclosed barrel block', () => viewer.blockAt(barrel)?.name === 'barrel')
    const hiddenWindow = await Promise.race([viewer.openContainer(viewer.blockAt(barrel)), delay(8000).then(() => { throw Error('enclosed barrel open timeout') })])
    const emeralds = hiddenWindow.containerItems().filter(i => i.name === 'emerald').reduce((n, i) => n + i.count, 0)
    if (emeralds !== 2) { failures.push(`enclosed barrel had ${emeralds} emeralds`); console.log(`FAIL enclosed barrel has ${emeralds} emeralds`) }
    else console.log('PASS opening enclosed barrel sends real contents')
    hiddenWindow.close()
    await command(bot, 'setblock 983 204 985 minecraft:air')
    await expect('sign text revealed after adjacent block removed', () => signTag().includes('L15SECRET'))
    await command(bot, 'setblock 983 201 985 minecraft:air')
    await command(bot, 'setblock 984 202 985 minecraft:air')
    await command(bot, 'tp L15BlockViewer 982.5 201 985.5')
    await expect('chest revealed once a neighbour is air', () => viewer.blockAt(chest)?.name === 'chest')
    await delay(500)
    const window = await Promise.race([viewer.openChest(viewer.blockAt(chest)), delay(8000).then(() => { throw Error('open chest timeout') })])
    const count = window.containerItems().filter(i => i.name === 'diamond').reduce((n, i) => n + i.count, 0)
    if (count !== 3) { failures.push(`opened chest had ${count} diamonds`); console.log(`FAIL opened chest has ${count} diamonds`) }
    else console.log('PASS opened chest sends real contents')
    window.close()
  } finally { viewer.end() }
  if (failures.length) throw new Error(failures.join('; '))
})
