const { runCheck, arena, command, waitFor, connect } = require('../lib')
runCheck('LEAF-MOD-PERMISSION', async bot => {
  const messages = []
  bot.on('messagestr', s => messages.push(s))
  await arena(bot)
  await command(bot, 'perm')
  await waitFor(() => messages.some(s => s.includes('perm self=4')), 5000, 'operator reports permission level 4')
  console.log('PASS operator reports permission level 4')
  let guest
  try {
    const guestMessages = []
    guest = await connect(() => {}, 'LeafGuest')
    guest.on('messagestr', s => guestMessages.push(s))
    await command(guest, 'perm')
    await waitFor(() => guestMessages.some(s => s.includes('perm self=0')), 5000, 'non-operator reports permission level 0')
    console.log('PASS non-operator reports permission level 0')
  } finally {
    guest?.end()
  }
})
