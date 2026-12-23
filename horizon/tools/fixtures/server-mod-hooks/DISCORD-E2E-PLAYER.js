// A scripted player for discord_bot_e2e.py: joins as the name in $PLAYER, prints every chat line as `LINE: ...`,
// and runs stdin commands: `say <text>` (chat or /command), `quit`.
const readline = require('node:readline')
const { connect, delay } = require('../lib')
;(async () => {
  const bot = await connect(() => {}, process.env.PLAYER || 'HarnessBot')
  bot.on('messagestr', s => console.log(`LINE: ${s}`))
  bot.on('death', () => console.log('EVENT: death'))
  console.log('READY')
  const rl = readline.createInterface({ input: process.stdin })
  for await (const line of rl) {
    if (line === 'quit') break
    if (line.startsWith('say ')) bot.chat(line.slice(4))
  }
  await delay(300)
  bot.end()
  process.exit(0)
})().catch(e => { console.log(`ERROR: ${e.message}`); process.exit(1) })
