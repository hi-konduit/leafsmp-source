const fs = require('node:fs')
const path = require('node:path')
const { runCheck, connect, arena, command, chat, waitFor, delay, Vec3 } = require('../lib')
const { layout } = require('../slot')
runCheck('LEAF-SERVER-MODS', async bot => {
  const seen = () => fs.readFileSync(path.join(layout().dir, 'logs/LEAF-SERVER-MODS.events.jsonl'), 'utf8')
    .trim().split('\n').map(l => JSON.parse(l)).filter(e => e.type === 'chat').map(e => e.text)
  const failures = []
  async function expect(name, predicate) {
    try {
      await waitFor(() => seen().some(predicate), 2500, name)
      console.log(`PASS ${name}`)
    } catch (e) { failures.push(name); console.log(`FAIL ${name}`) }
  }
  await expect('welcome join', s => s.includes('[Welcome] Welcome, HarnessBot!'))
  await expect('join hook and online snapshot', s => s.includes('joined HarnessBot online=1'))
  await command(bot, 'online')
  await expect('welcome command', s => s === 'HarnessBot (overworld)')
  await command(bot, 'hooks')
  await expect('tick hook', s => /ticks=[1-9][0-9]*/.test(s))
  await command(bot, 'hooks error')
  await expect('command error feedback', s => s === 'hook error')
  await chat(bot, 'leaf-hook-chat')
  await expect('chat hook', s => s.includes('chat HarnessBot leaf-hook-chat'))
  let other
  try {
    other = await connect(() => {}, 'LeafGuest')
    await command(other, 'hooks')
    await delay(300)
    const before = seen().length
    other.quit()
    await waitFor(() => seen().length > before, 3000, 'leave traffic')
    await expect('leave hook and online snapshot', s => s.includes('left LeafGuest online=1'))
  } finally { other?.end() }
  await arena(bot)
  await command(bot, 'setblock 2 201 0 minecraft:oak_log[axis=x]')
  await waitFor(() => bot.blockAt(new Vec3(2, 201, 0))?.name === 'oak_log', 5000, 'log setup')
  await bot.dig(bot.blockAt(new Vec3(2, 201, 0)))
  await expect('block broken with player and state', s => s.includes('broken HarnessBot 2,201,0 minecraft:oak_log[axis=x]'))
  await command(bot, 'mined')
  await expect('welcome mined count', s => /You broke [1-9][0-9]* block\(s\)/.test(s))
  await command(bot, 'give @s minecraft:oak_log 1')
  await waitFor(() => bot.inventory.items().some(i => i.name === 'oak_log'), 5000, 'log item setup')
  await bot.equip(bot.inventory.items().find(i => i.name === 'oak_log'), 'hand')
  await bot.placeBlock(bot.blockAt(new Vec3(2, 200, 0)), new Vec3(0, 1, 0))
  await expect('block placed with player and state', s => s.includes('placed HarnessBot 2,201,0 minecraft:oak_log[axis=y]'))
  if (failures.length) throw new Error(failures.join('; '))
})
