// Shared helpers for the L16 cave-hiding checks.
const { command } = require('../lib')

// Fill a box with `block` in slabs under the /fill limit (32768 blocks).
async function fillBox(bot, [x0, y0, z0], [x1, y1, z1], block, prefix = '') {
  const area = (x1 - x0 + 1) * (z1 - z0 + 1)
  const layers = Math.max(1, Math.floor(30000 / area))
  for (let y = y0; y <= y1; y += layers) {
    await command(bot, `${prefix}fill ${x0} ${y} ${z0} ${x1} ${Math.min(y + layers - 1, y1)} ${z1} ${block}`)
  }
}

module.exports = { fillBox }
