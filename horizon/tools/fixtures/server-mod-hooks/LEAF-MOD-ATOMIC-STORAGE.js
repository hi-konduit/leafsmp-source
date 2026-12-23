const fs = require('node:fs')
const path = require('node:path')
const { runCheck, command, waitFor } = require('../lib')
const { layout } = require('../slot')
runCheck('LEAF-MOD-ATOMIC-STORAGE', async bot => {
  const file = path.join(layout().dir, 'horizon-mods/.horizon-mod-data/server_hooks/atomic-probe')
  await command(bot, 'store write first')
  await waitFor(() => fs.existsSync(file) && fs.readFileSync(file, 'utf8') === 'first', 5000, 'first stored value')
  const fd = fs.openSync(file, 'r')
  try {
    await command(bot, 'store write second')
    await waitFor(() => fs.readFileSync(file, 'utf8') === 'second', 5000, 'replacement value')
    console.log('PASS replacement is readable')
    const prior = fs.readFileSync(fd, 'utf8')
    if (prior !== 'first') throw new Error(`atomic replace changed an already open file: ${prior}`)
    console.log('PASS existing readers retain the complete previous value')
  } finally { fs.closeSync(fd) }
})
