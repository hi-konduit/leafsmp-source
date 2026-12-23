// Run a list of op commands on the slot (env OPS_JSON = ["cmd", ...]); used to place the real vault blocks and Autumn table.
const { runCheck, arena, command, delay } = require('../lib')
runCheck('SLOT17-OPS', async bot => {
  await arena(bot)
  const lines = []
  bot.on('messagestr', l => lines.push(l))
  for (const c of JSON.parse(process.env.OPS_JSON)) {
    const from = lines.length
    await command(bot, c)
    await delay(c.startsWith('forceload') || c.includes('forceload') ? 2500 : 500)
    console.log(`> ${c}  =>  ${lines.slice(from).join(' | ').slice(0, 160)}`)
  }
}, { timeoutMs: 300000 })
