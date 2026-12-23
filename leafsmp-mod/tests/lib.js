// Minimal Mineflayer helpers for the Leaf SMP 2-bot stress test (ViaProxy 127.0.0.1:35727 -> server 25570).
const mineflayer = require('mineflayer')
const delay = ms => new Promise(r => setTimeout(r, ms))
async function waitFor(cond, timeout = 10000, reason = 'timeout') {
  const end = Date.now() + timeout
  while (Date.now() < end) { const v = await cond(); if (v) return v; await delay(50) }
  throw new Error(typeof reason === 'function' ? reason() : reason)
}
async function connect(username, { port = 35727, version = '1.21.11' } = {}) {
  const bot = mineflayer.createBot({ host: '127.0.0.1', port, username, auth: 'offline', version, hideErrors: true })
  bot.lines = []
  bot.on('messagestr', s => bot.lines.push(s))
  bot.fail = null
  bot.on('error', e => { bot.fail = e })
  bot.on('kicked', r => { bot.fail = new Error('kicked ' + JSON.stringify(r)) })
  // Since 1.21.2 clients end each movement packet with tick_end; since 1.21.6 sneak ids shifted by 2.
  const write = bot._client.write.bind(bot._client)
  bot._client.write = (name, data) => {
    if (name === 'entity_action' && typeof data.actionId === 'number' && data.actionId >= 2) data = { ...data, actionId: data.actionId - 2 }
    const r = write(name, data)
    if (name === 'position' || name === 'position_look') write('tick_end', {})
    return r
  }
  await waitFor(() => { if (bot.fail) throw bot.fail; return bot.entity && bot.world }, 40000, 'join timeout ' + username)
  await delay(1500)
  return bot
}
const cmd = async (bot, text) => { bot.lines.push('>> ' + text); bot.chat(text.startsWith('/') ? text : '/' + text); await delay(350) }
// Run a command and return the chat lines it produced.
async function ask(bot, text, wait = 700) {
  const n = bot.lines.length
  await cmd(bot, text); await delay(wait)
  return bot.lines.slice(n + 1)
}
// Vanilla right-click on an entity sends interact_at then interact; the host fires its mob hook on that pair
// (mineflayer's activateEntity sends only the plain interact, which the hook never sees).
function rightClick(bot, e) {
  bot._client.write('use_entity', { target: e.id, mouse: 2, x: 0, y: 1, z: 0, hand: 0, sneaking: false })
  bot._client.write('use_entity', { target: e.id, mouse: 0, hand: 0, sneaking: false })
}
module.exports = { rightClick, mineflayer, delay, waitFor, connect, cmd, ask }
