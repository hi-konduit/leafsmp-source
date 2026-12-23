const { runCheck, arena, command, waitFor, delay } = require('../lib')
// A swap hook reads the offhand as it was before the swap: the fixture reports it.
runCheck('LEAF-MOD-SWAP-OFFHAND', async bot => {
  let lines = []
  bot.on('messagestr', s => lines.push(s))
  await arena(bot)
  await command(bot, 'clear @s')
  await command(bot, 'inv clear cursor')
  await command(bot, 'inv set offhand minecraft:stick 1')
  await delay(600)
  lines = []
  bot._client.write('block_dig', { status: 6, location: { x: 0, y: 0, z: 0 }, face: 0, sequence: 0 })
  await waitFor(() => lines.some(s => s.includes('swap HarnessBot')), 4000, 'swap hook message')
  const line = lines.find(s => s.includes('swap HarnessBot'))
  if (!/offhand=\S*stick/.test(line)) throw new Error(`the swap hook could not read the offhand: ${line}`)
  console.log(`PASS the swap hook reads the offhand before the swap: ${line}`)
})
