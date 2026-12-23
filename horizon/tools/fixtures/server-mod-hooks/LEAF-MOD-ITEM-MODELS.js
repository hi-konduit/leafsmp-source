const { runCheck, arena, command, waitFor } = require('../lib')
runCheck('LEAF-MOD-ITEM-MODELS', async bot => {
  await arena(bot)
  const lines = []
  bot.on('messagestr', s => lines.push(s))
  await command(bot, 'inv set 0 minecraft:golden_apple 2 Leaf_Shard - {leafsmp_shard:1b} leafsmp:leaf_shard 1001')
  await waitFor(() => bot.inventory.slots[36]?.name === 'golden_apple', 5000, 'modeled stack reaches client')
  const item = bot.inventory.slots[36]
  console.log('Client modeled stack:', JSON.stringify(item))
  const components = JSON.stringify(item.components)
  if (!components.includes('leafsmp:leaf_shard') || !components.includes('1001')) {
    throw new Error(`client missing model components: ${components}`)
  }
  await command(bot, 'inv get 0')
  await waitFor(() => lines.some(s => s.includes('model=Some("leafsmp:leaf_shard")') && s.includes('cmd=Some(1001.0)')), 5000, 'model fields round trip through host')
  console.log('PASS item_model and custom_model_data reach client and round trip to mod')
  await command(bot, 'clear @s')
})
