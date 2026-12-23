const { runCheck, command, delay, assertConnected, waitFor } = require('../lib')
// 1.21.11 -> slot ViaProxy -> 26.3. UntrustedSlot component data has a byte length.
runCheck('CREATIVE-SLOT-NBT', async bot => {
  await command(bot, 'gamemode creative @s')
  function slot(itemId, components = [], itemCount = 1) {
    bot._client.write('set_creative_slot', { slot: 36, item: {
      itemCount, itemId, addedComponentCount: components.length,
      removedComponentCount: 0, components, removeComponents: []
    } })
  }
  const string = text => { const b = Buffer.from(text); return Buffer.concat([Buffer.from([b.length >> 8, b.length & 255]), b]) }
  const text = value => Buffer.concat([Buffer.from([8]), string(value)])
  slot(bot.registry.itemsByName.stone.id)
  await delay(500); assertConnected(bot)
  console.log('PASS plain creative slot')
  slot(bot.registry.itemsByName.diamond.id, [{ type: 'custom_name', data: text('Creative regression gem') }])
  await delay(750); assertConnected(bot)
  // Read server state, not mineflayer's optimistic local creative inventory.
  let lines = []
  bot.on('messagestr', s => lines.push(s))
  await command(bot, 'data get entity @s Inventory')
  await waitFor(() => lines.some(s => s.includes('Creative regression gem')), 5000, 'server did not retain renamed item')
  console.log('PASS renamed item retained by server')
  const utf8 = value => Buffer.concat([Buffer.from([Buffer.byteLength(value)]), Buffer.from(value)])
  const book = Buffer.concat([utf8('Notes'), Buffer.from([0]), utf8('HarnessBot'),
    Buffer.from([0, 1]), text('Creative book page'), Buffer.from([0, 1])])
  slot(bot.registry.itemsByName.written_book.id, [{ type: 'written_book_content', data: book }])
  await delay(750); assertConnected(bot)
  lines = []
  await command(bot, 'data get entity @s Inventory')
  await waitFor(() => lines.some(s => s.includes('Creative book page')), 5000, 'server did not retain written book')
  console.log('PASS written book retained by server')
  slot(0, [], 0)
  await delay(500); assertConnected(bot)
  console.log('PASS empty creative slot; connection survives')
})
