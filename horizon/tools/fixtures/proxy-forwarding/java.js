const home = process.env.HOME
const { connect, delay } = require(home + '/horizon-eval/harness/agent-harness/e2e/bot/lib')
;(async () => {
  const bot = await connect(() => {}, 'HarnessBot')
  try {
    await delay(1500)
    console.log('PASS Java ViaProxy → Velocity → Horizon spawn', bot.entity.position.toString())
  } finally { bot.end() }
})().catch(e => { console.error('FAIL', e.stack); process.exit(1) })
