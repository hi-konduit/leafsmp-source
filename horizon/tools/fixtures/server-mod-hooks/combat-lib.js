// Shared helpers for the L8 combat checks (PEARL-WIND-COMBO, SPEAR-JAB, LUNGE).
const { connect, command, waitFor, delay, assertConnected } = require('../lib')

// A second player, joined through the same ViaProxy endpoint as the harness bot.
async function joinSecond(bot, username = 'L8Target') {
  const other = await connect(created => { created.harnessEvent = bot.harnessEvent }, username)
  other.on('messagestr', text => bot.harnessEvent?.('chat', { who: username, text }))
  bot.harnessEvent?.('secondPlayer', { username, id: other.entity.id })
  return other
}

// `data get entity` for a handful of numeric fields (one atomic snapshot).
async function entityNumbers(bot, selector, fields) {
  let values
  const listener = text => {
    if (!text.includes('following entity data:')) return
    const found = Object.fromEntries(fields.map(field => {
      const match = text.match(new RegExp(`(?:[,{]\\s*)"?${field}"?\\s*:\\s*(-?\\d+(?:\\.\\d+)?(?:[Ee][+-]?\\d+)?)`))
      return [field, match ? Number(match[1]) : NaN]
    }))
    if (Object.values(found).every(Number.isFinite)) values = found
  }
  bot.on('messagestr', listener)
  try {
    await command(bot, `data get entity ${selector}`)
    await waitFor(() => values, 5000, `no numeric NBT response: ${selector} ${fields.join(',')}`)
    return values
  } finally { bot.removeListener('messagestr', listener) }
}

module.exports = { joinSecond, entityNumbers, delay, assertConnected }
