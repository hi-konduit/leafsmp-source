// Uses the existing slot-selected bot harness; real portal blocks and normal packets.
const home = process.env.HOME
const cp = require('node:child_process')
const assert = require('node:assert/strict')
const { runCheck, arena, command, waitFor, delay, Vec3 } = require(home + '/horizon-eval/harness/agent-harness/e2e/bot/lib')
const enabled = process.env.EXPECT_END === '1'
const id = enabled ? 'END-POLICY-ENABLED' : 'END-POLICY-DISABLED'
function admin(text) {
  const out = cp.execFileSync(process.env.HORIZON_SERVER_BIN, ['--dir', home + '/pumpkin-e2e-18', 'cmd', text], { encoding: 'utf8' }).trim()
  console.log('ADMIN', text, JSON.stringify(out))
  return out
}
runCheck(id, async bot => {
  await arena(bot)
  await command(bot, 'gamemode creative @s')
  await command(bot, 'setblock 3 201 0 minecraft:end_portal')
  await waitFor(() => bot.blockAt(new Vec3(3, 201, 0))?.name === 'end_portal', 5000, 'real End portal not observed')
  assert(admin('execute if block 3 201 0 minecraft:end_portal').includes('Test passed'))
  let respawns = 0
  bot._client.on('respawn', () => { respawns++ })
  await command(bot, 'tp @s 3.5 201 0.5')
  if (enabled) {
    await waitFor(() => /the_end/.test(String(bot.game.dimension)), 15000, 'enabled portal did not enter End')
    assert(respawns > 0, 'missing dimension-change packet')
    assert(admin('data get entity HarnessBot Dimension').includes('minecraft:the_end'))
    console.log('PASS allow_end=true control: same portal enters End')
  } else {
    await waitFor(() => bot.entity.position.distanceTo(new Vec3(3.5, 201, 0.5)) < 0.2, 5000, 'bot did not enter portal volume')
    for (let i = 0; i < 30; i++) {
      await delay(100)
      assert.match(String(bot.game.dimension), /overworld/)
      assert.equal(respawns, 0, 'disabled portal changed dimension')
    }
    assert(admin('data get entity HarnessBot Dimension').includes('minecraft:overworld'))
    assert(admin('execute if block 3 201 0 minecraft:end_portal').includes('Test passed'))
    console.log('PASS allow_end=false: player inside End portal stays in overworld for 3 seconds')
  }
})
