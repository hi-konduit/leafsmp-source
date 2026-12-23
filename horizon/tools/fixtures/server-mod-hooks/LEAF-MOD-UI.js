const fs = require('node:fs')
const path = require('node:path')
const { runCheck, connect, arena, command, waitFor, delay } = require('../lib')
const { layout } = require('../slot')

runCheck('LEAF-MOD-UI', async bot => {
  const messages = () => fs.readFileSync(path.join(layout().dir, 'logs/LEAF-MOD-UI.events.jsonl'), 'utf8')
    .trim().split('\n').filter(Boolean).map(JSON.parse).filter(e => e.type === 'chat').map(e => e.text)
  const failures = []
  async function expect(name, condition) {
    try { await waitFor(condition, 5000, name); console.log(`PASS ${name}`) }
    catch { failures.push(name); console.log(`FAIL ${name}`) }
  }
  const has = text => messages().some(s => s.includes(text))

  let lastActionBar = ''
  bot._client.on('action_bar', p => {
    try { lastActionBar = JSON.stringify(p) } catch {}
  })

  let lastTitle = ''
  let lastSubtitle = ''
  bot._client.on('set_title_text', p => {
    try { lastTitle = JSON.stringify(p) } catch {}
  })
  bot._client.on('set_title_subtitle', p => {
    try { lastSubtitle = JSON.stringify(p) } catch {}
  })
  bot.on('title', text => {
    lastTitle = text
  })

  let clearedTitles = false
  bot._client.on('clear_titles', () => {
    clearedTitles = true
  })

  // Sidebar state comes from the vanilla scoreboard packets, not mineflayer's
  // scoreboard model: objective add/remove (action 0/1) and SetScore entries.
  let sidebarTitle = ''
  let sidebarRemoved = false
  const sidebarScores = {}
  bot._client.on('scoreboard_objective', p => {
    if (p.name !== 'sidebar') return
    if (p.action === 1) sidebarRemoved = true
    if (p.action === 0) sidebarTitle = JSON.stringify(p.displayText)
  })
  bot._client.on('scoreboard_score', p => {
    if (p.scoreName === 'sidebar') sidebarScores[p.itemName] = p.value
  })

  await arena(bot)
  await command(bot, 'clear @s')

  // 1. Action bar
  await command(bot, 'ui actionbar Hello_ActionBar')
  await expect('action bar message delivered', () => has('ui actionbar ok=true') && lastActionBar.includes('Hello_ActionBar'))

  // 2. Title and Subtitle
  await command(bot, 'ui title Title_Alpha Subtitle_Beta 10 50 10')
  await expect('title delivered', () => has('ui title ok=true') && lastTitle.includes('Title_Alpha'))
  await expect('subtitle delivered', () => lastSubtitle.includes('Subtitle_Beta'))

  // 3. Clear title
  await command(bot, 'ui cleartitle true')
  await expect('clear title resets titles', () => has('ui cleartitle ok=true') && clearedTitles)

  // 4. Boss bar create
  await command(bot, 'ui bossbar create leaf:boss Wither_King 0.8 red notched-six')
  await expect('boss bar created with title and health', () => has('ui bossbar create ok=true') &&
    bot.bossBars.some(b => b.title.toString().includes('Wither_King') && Math.abs(b.health - 0.8) < 0.05))

  // 5. Boss bar update
  await command(bot, 'ui bossbar update leaf:boss Wither_King_Enraged 0.4 purple notched-twenty')
  await expect('boss bar updated with new title and health', () => has('ui bossbar update ok=true') &&
    bot.bossBars.some(b => b.title.toString().includes('Wither_King_Enraged') && Math.abs(b.health - 0.4) < 0.05))

  // 6. Boss bar remove
  await command(bot, 'ui bossbar remove leaf:boss')
  await expect('boss bar removed', () => has('ui bossbar remove ok=true') &&
    !bot.bossBars.some(b => b.title.toString().includes('Wither_King')))

  // 7. Sidebar set & scores
  await command(bot, 'ui sidebar set Leaf_Board Line_Alpha Line_Beta Line_Gamma')
  await expect('sidebar objective created with title', () => has('ui sidebar set ok=true') &&
    sidebarTitle.includes('Leaf_Board'))

  await expect('sidebar scores populated with lines', () =>
    sidebarScores.Line_Alpha === 3 && sidebarScores.Line_Beta === 2 && sidebarScores.Line_Gamma === 1)

  // 8. Sidebar clear
  sidebarRemoved = false
  await command(bot, 'ui sidebar clear')
  await expect('sidebar cleared', () => has('ui sidebar clear ok=true') && sidebarRemoved)

  if (failures.length) throw new Error(failures.join('; '))
})
