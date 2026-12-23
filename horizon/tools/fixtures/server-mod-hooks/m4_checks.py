#!/usr/bin/env python3
"""Explicit-slot M4 evidence runner. Never generates or replaces the world.

Fresh-state scenarios reset only the disposable slot's mod/player state while
stopped. Ability pairs share state and process. Originals are backed up once.
"""
import os
import re
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time

# The checkout this script lives in (tools/fixtures/server-mod-hooks/), so a worktree tests itself.
REPO = Path(os.environ.get('M4_REPO', Path(__file__).resolve().parents[3]))
SLOT_NUMBER = int(os.environ['E2E_SLOT'])
# Each lane owns its disposable slot; only the listed ones may be reset by this runner.
ALLOWED_SLOTS = {int(n) for n in os.environ.get('M4_ALLOWED_SLOTS', '16,18').split(',') if n.strip()}
if SLOT_NUMBER not in ALLOWED_SLOTS:
    raise RuntimeError(f'm4 checks reset the slot they run on: E2E_SLOT={SLOT_NUMBER} is not in M4_ALLOWED_SLOTS={sorted(ALLOWED_SLOTS)}')
SLOT = Path.home() / f'pumpkin-e2e-{SLOT_NUMBER}'
HARNESS = Path.home() / 'horizon-eval/harness/agent-harness/e2e'
EVIDENCE = REPO / os.environ.get('M4_EVIDENCE', 'docs/leaf-mods/evidence/m4')
BACKUP = SLOT / 'm4-original'
ENV = dict(os.environ, E2E_SLOT=str(SLOT_NUMBER), M4_REPO=str(REPO),
           HORIZON_SERVER_BIN=os.environ.get('HORIZON_SERVER_BIN', str(REPO / 'target/fast/horizon-server')))

def identities():
    found = []
    for proc in Path('/proc').iterdir():
        if not proc.name.isdigit():
            continue
        try:
            cwd = (proc / 'cwd').resolve()
            exe = (proc / 'exe').resolve()
            if cwd in (SLOT, SLOT / 'proxy') and exe.name.removesuffix(' (deleted)') in ('horizon-server', 'horizon-client', 'java'):
                found.append((int(proc.name), exe, cwd))
        except OSError:
            pass
    return found

def stop():
    known = identities()
    subprocess.run(['./server.sh', 'stop'], cwd=HARNESS, env=ENV, check=False)
    # server.sh may remove a pid file while the engine remains alive.
    for pid, exe, cwd in known:
        proc = Path(f'/proc/{pid}')
        if proc.exists() and (proc / 'exe').resolve() == exe and (proc / 'cwd').resolve() == cwd:
            os.kill(pid, signal.SIGINT)
    deadline = time.monotonic() + 45
    while identities() and time.monotonic() < deadline:
        time.sleep(.2)
    if identities():
        raise RuntimeError(f'slot {SLOT_NUMBER} did not stop: {identities()}')

def warn_stale_engine_pin():
    # A slot's server.toml [engine] path pins the game program; the server binary under test is not what runs the game then.
    # A pin to an older client silently hid engine fixes (sneak events, pearls, spear jab, Lunge) behind failing checks.
    toml = SLOT / 'server.toml'
    pin = re.search(r'^"?path"?\s*=\s*"([^"]+)"', toml.read_text().split('[engine]', 1)[1], re.M) if toml.exists() and '[engine]' in toml.read_text() else None
    beside = Path(ENV['HORIZON_SERVER_BIN']).with_name('horizon-client')
    if pin and Path(pin.group(1)).resolve() != beside.resolve():
        print(f'WARNING: slot {SLOT_NUMBER} server.toml [engine] path = {pin.group(1)} is not the client beside {ENV["HORIZON_SERVER_BIN"]} ({beside}); the checks run that older game program', flush=True)

def start():
    warn_stale_engine_pin()
    available = int(next(l.split()[1] for l in Path('/proc/meminfo').read_text().splitlines() if l.startswith('MemAvailable:')))
    print(f'MemAvailable: {available} kB', flush=True)
    if available < 4 * 1024 * 1024:
        raise RuntimeError('Less than 4 GiB available; refusing server start')
    subprocess.run(['systemd-run', '--user', '--scope', f'--unit=m4-slot{SLOT_NUMBER}-{time.time_ns()}', '-p', 'MemoryMax=3G', '-p', 'MemorySwapMax=0', 'env', f'E2E_SLOT={SLOT_NUMBER}', f'HORIZON_SERVER_BIN={ENV["HORIZON_SERVER_BIN"]}', './server.sh', 'start'], cwd=HARNESS, env=ENV, check=True)
    # TCP readiness alone does not prove enabled mods initialized successfully.
    startup = (SLOT / 'logs/latest.log').read_text()
    failures = [line for line in startup.splitlines() if 'Horizon: mod ' in line and 'did not start:' in line]
    if failures:
        raise RuntimeError('Enabled mod failed startup: ' + '\n'.join(failures))

# Temporary slot-config changes some checks demand (each says so at the top); never shipped. (regex, replacement, flags)
M = re.M
CONFIG_TWEAKS = {
    # Altars on the admin's feet, not at the temple's fixed altar site.
    'LEAF-SMP-ALTARS': [(r'(\[temples\]\s*\nenabled = )true', r'\1false', 0)],
    'LEAF-SMP-JUICE': [(r'(\[temples\]\s*\nenabled = )true', r'\1false', 0), (r'\A', 'alt_min_playtime_minutes = 0\nalt_drop_cooldown_minutes = 0\n', 0)],
    'LEAF-SMP-ALTARS-RESTART': [(r'(\[temples\]\s*\nenabled = )true', r'\1false', 0)],
    # "Played 60 minutes" gates: one minute instead (the checks wait 65 s of playtime).
    # Checks that need a death to drop a shard: the anti-alt gates (60 min played, per-killer cooldown) off.
    'LEAF-SMP-REGISTRY': [(r'\A', 'alt_min_playtime_minutes = 0\nalt_drop_cooldown_minutes = 0\n', 0)],
    'LEAF-SMP-L23': [(r'\A', 'alt_min_playtime_minutes = 0\nalt_drop_cooldown_minutes = 0\n', 0)],
    'LEAF-SMP-REFER': [(r'\A', 'alt_min_playtime_minutes = 1\n', 0)],
    'LEAF-SMP-CHALLENGE-REROLL': [(r'\A', 'alt_min_playtime_minutes = 1\n', 0), (r'^reroll_free_minutes = \d+', 'reroll_free_minutes = 1', M)],
    'LEAF-SMP-NEWBIE-PROTECTION-EXPIRY': [(r'^minutes = 10$', 'minutes = 0.3', M)],
    'LEAF-SMP-TEMPLES-BOSS': [(r'^boss_empty_seconds = \d+', 'boss_empty_seconds = 20', M)],
    'LEAF-SMP-TEMPLES-REPAIR': [(r'^repair_minutes = \d+', 'repair_minutes = 1', M)],
    # POI self-repair (snapshot.rs): a pass every minute; the blueprint repair off so only the snapshot mends.
    'LEAF-POI-MEND': [(r'^mend_minutes = \d+', 'mend_minutes = 1', M), (r'^repair_minutes = \d+', 'repair_minutes = 0', M)],
    # Death graves: expire after 12 min (production: 12 h); POI mend every minute, blueprint repair off.
    'LEAF-GRAVES': [(r'^mend_minutes = \d+', 'mend_minutes = 1', M), (r'^repair_minutes = \d+', 'repair_minutes = 0', M),
                    (r'^expire_hours = [0-9.]+', 'expire_hours = 0.2', M)],
    'LEAF-SMP-TEMPLES-SPRING-RESPAWN': [(r'^respawn_seconds = (?:120|180)$', 'respawn_seconds = 10', M)],
    # Ad rank needs a link to hand out (any placeholder URL); the hook secret is written by the check itself.
    'LEAF-RANKS': [(r'^link_url = ""', 'link_url = "https://example.invalid/loot-link"', M)],
    # Every [temples.keys] fun flag and netherite.announce off (LEAF-FUN, phase off).
    'LEAF-FUN-OFF': [(r'^vault_fx = true', 'vault_fx = false', M), (r'^announce_rare_open = true', 'announce_rare_open = false', M),
                     (r'^rare_key_fx = true', 'rare_key_fx = false', M), (r'^announce_rare_key = true', 'announce_rare_key = false', M),
                     (r'^announce = true', 'announce = false', M)],
    # Always-on waves + chest restock: short gaps/breaks so six waves and a reset fit in a check.
    'LEAF-AUTO-WAVES': [(r'^vanish_seconds = \d+', 'vanish_seconds = 2', M), (r'^wave_gap_seconds = \d+', 'wave_gap_seconds = 1', M),
                        (r'^break_min_seconds = \d+', 'break_min_seconds = 6', M), (r'^break_max_seconds = \d+', 'break_max_seconds = 8', M),
                        (r'^empty_reset_seconds = \d+', 'empty_reset_seconds = 4', M),
                        # Glow window every 8 s for 3 s (production: 30 s / 5 s) so the check sees it.
                        (r'^glow_every_seconds = \d+', 'glow_every_seconds = 8', M), (r'^glow_seconds = \d+', 'glow_seconds = 3', M)],
    'LEAF-SMP-TEMPLES-AUTUMN-BOOKS': [(r'(temple = "autumn"\nfrom = "\*"\nitem = "minecraft:enchanted_book"\ncomponents = \'[^\']*\'\nchance = )[0-9.]+', r'\g<1>1.0', 0)],
}

def prepare(altar=20, leaf=True, protect=False, tweaks=(), layout=None):
    stop()
    modlist = SLOT / 'horizon-mods.txt'
    original = BACKUP / 'horizon-mods.txt'
    if not original.exists():
        original.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(modlist, original)
    text = modlist.read_text()
    import re
    # The client rewrites this file with only the mods that are on, so a
    # `mod.leafsmp:false` line can be gone: add the line when it is missing.
    if re.search(r'mod.leafsmp:(?:true|false)', text):
        text = re.sub(r'mod.leafsmp:(?:true|false)', f'mod.leafsmp:{str(leaf).lower()}', text)
    else:
        text += f'mod.leafsmp:{str(leaf).lower()}\n'
    # The checks' `inv set`, `give` helpers etc. come from the server_hooks fixture mod; the client may have rewritten the list without it.
    if re.search(r'mod.server_hooks:(?:true|false)', text):
        text = re.sub(r'mod.server_hooks:(?:true|false)', 'mod.server_hooks:true', text)
    else:
        text += 'mod.server_hooks:true\n'
    modlist.write_text(text)
    # The slot's world folder is whatever server.toml [world] name says (not always "world").
    world = re.search(r'^name = "([^"]+)"', (SLOT / 'server.toml').read_text().split('[world]', 1)[1], re.M).group(1)
    paths = [f'{world}/players/data', 'horizon-mods/.horizon-mod-data/leafsmp',
             f'{world}/dimensions/minecraft/overworld/entities']
    for rel in paths:
        src, backup = SLOT / rel, BACKUP / rel
        if src.exists() and not backup.exists():
            backup.parent.mkdir(parents=True, exist_ok=True)
            shutil.copytree(src, backup)
        if src.exists():
            shutil.rmtree(src)
        src.mkdir(parents=True)
    config = Path(os.environ.get('M4_CONFIG', REPO / 'mods-local/leafsmp/config.toml')).read_text()
    # Production configuration, loaded by a real restart. Short cooldowns keep
    # repeated integration scenarios bounded; each check still proves refusal.
    for season, seconds in [('winter', 10), ('summer', 10), ('spring', 2)]:
        import re
        config = re.sub(rf'{season}_cooldown_seconds = \d+', f'{season}_cooldown_seconds = {seconds}', config)
    config = re.sub(r'spring_build_seconds = \d+', 'spring_build_seconds = 6', config)
    config = re.sub(r'base_cooldown_seconds = \d+', 'base_cooldown_seconds = 2', config)
    # The teleport check waits these out (LEAF-SMP-TELEPORT.js).
    for key, seconds in [('request_seconds', 6), ('combat_seconds', 8), ('cooldown_seconds', 10)]:
        config = re.sub(rf'^{key} = \d+', f'{key} = {seconds}', config, flags=re.M)
    # New-player PvP protection would block the bots' fights in every other check; only its own check runs with it on.
    if not protect:
        config = re.sub(r'(\[newbie_protection\]\s*\nenabled = )true', r'\1false', config)
    for pattern, repl, flags in tweaks:
        config = re.sub(pattern, repl, config, flags=flags)
    config = config.replace('altar_duration_seconds = 3600', f'altar_duration_seconds = {altar}')
    (SLOT / paths[1] / 'config.toml').write_text(config)
    if layout:
        shutil.copy2(REPO / layout, SLOT / paths[1] / 'temples-layout.toml')
        ENV['FUN_LAYOUT'] = layout
    start()

def check(name, label, phase=None):
    env = dict(ENV)
    if phase:
        env['LEAF_SMP_PHASE'] = phase
    output = EVIDENCE / f'{label}-{name}.log'
    with output.open('w') as log:
        result = subprocess.run(['./node22.sh', f'bot/checks/{name}.js'], cwd=HARNESS, env=env, stdout=log, stderr=subprocess.STDOUT)
    print(f'{name} {label}: exit {result.returncode}\n{output.read_text()}', flush=True)
    return result.returncode == 0

def install_checks():
    for folder in [REPO / 'mods-local/leafsmp/checks', REPO / 'tools/fixtures/server-mod-hooks']:
        for p in folder.glob('*.js'):
            shutil.copy2(p, HARNESS / 'bot/checks' / p.name)

if __name__ == '__main__':
    EVIDENCE.mkdir(parents=True, exist_ok=True)
    install_checks()
    mode = sys.argv[1]
    ok = True
    try:
        if mode == 'smp':
            for name in sorted((REPO / 'mods-local/leafsmp/checks').glob('LEAF-SMP-*.js'), key=lambda p: (p.stem.endswith('RESTART'), p.name)):
                if os.environ.get('M4_CHECKS') and name.stem not in os.environ['M4_CHECKS'].split(','):
                    continue
                for run in range(1, int(os.environ.get('M4_RUNS', '2')) + 1):
                    if run == 1 or name.stem in ['LEAF-SMP-REGISTRY', 'LEAF-SMP-ALTARS', 'LEAF-SMP-ALTARS-RESTART', 'LEAF-SMP-JUICE', 'LEAF-SMP-NEWBIE-PROTECTION'] or name.stem.startswith('LEAF-SMP-TEMPLES-RUN-'):
                        prepare(120 if name.stem.endswith('RESTART') else 20, protect=name.stem == 'LEAF-SMP-NEWBIE-PROTECTION', tweaks=CONFIG_TWEAKS.get(name.stem, ()))
                    label = f'{os.environ.get("M4_LABEL", "repeat")}-{run}'
                    if name.stem.endswith('ALTARS-RESTART') or name.stem == 'LEAF-SMP-TEMPLES-VAULT':
                        ok = check(name.stem, label + '-spawn', 'spawn') and ok
                        stop(); start()
                        ok = check(name.stem, label + '-resume', 'resume') and ok
                    else:
                        ok = check(name.stem, label) and ok
                    gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
                    with (EVIDENCE / f'{os.environ.get("M4_LABEL", "repeat")}-smp-logs-clean.log').open('a') as log:
                        log.write(f'{name.stem} run {run}: exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
                    ok = gate.returncode == 0 and ok
        elif mode == 'api':
            # Generic API checks run independently of leafsmp death/shard rules.
            # Use the real mod enable list, changed only while stopped.
            prepare(leaf=False)
            ok = check('LEAF-SERVER-MODS', 'final') and ok
            stop(); start()
            ok = check('LEAF-MODS-PERSISTENCE', 'final') and ok
            for name in sorted((REPO / 'tools/fixtures/server-mod-hooks').glob('LEAF-MOD-*.js')):
                ok = check(name.stem, 'final') and ok
            ok = check('RESPAWN-DEAD-REJOIN', 'final') and ok
            gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
            (EVIDENCE / 'final-api-logs-clean.log').write_text(f'exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
            ok = gate.returncode == 0 and ok
        elif mode == 'combat':
            # Player combat on joined players: pearls and wind charges, spear jabs, Lunge.
            prepare(leaf=False)
            for name in ['PEARL-WIND-COMBO', 'SPEAR-JAB', 'LUNGE', 'CLEAR-OTHER-PLAYER']:
                ok = check(name, 'final') and ok
            gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
            (EVIDENCE / 'final-combat-logs-clean.log').write_text(f'exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
            ok = gate.returncode == 0 and ok
        elif mode == 'l20':
            # Leaf engine rules: infinite trading, pearl glow, tripwire string dupe.
            prepare(leaf=False)
            for name in ['L20-INFINITE-TRADING', 'L20-PEARL-GLOW', 'L20-TRIPWIRE-DUPE', 'L20-NO-DUPES', 'L20-PISTON-DUPES']:
                ok = check(name, 'final') and ok
        elif mode == 'anti-seed':
            # [anti_seed] on the slot's server.toml: the login packet and a playable world.
            prepare(leaf=False)
            ok = check('ANTI-SEED', os.environ.get('M4_LABEL', 'final')) and ok
            gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
            (EVIDENCE / 'final-anti-seed-logs-clean.log').write_text(f'exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
            ok = gate.returncode == 0 and ok
        elif mode == 'bridge':
            # Discord bridge: leaf-bridge.json and a fresh secret in the slot, written while it is stopped.
            import json, secrets
            stop()
            (SLOT / 'leaf-bridge').mkdir(exist_ok=True)
            (SLOT / 'leaf-bridge/secret.txt').write_text(secrets.token_urlsafe(32))
            (SLOT / 'leaf-bridge/secret.txt').chmod(0o600)
            for f in ('links.json', 'censor.txt', 'block.txt'):
                (SLOT / 'leaf-bridge' / f).unlink(missing_ok=True)
            (SLOT / 'leaf-bridge.json').write_text(json.dumps({
                'bind': os.environ.get('BRIDGE_BIND', f'127.0.0.1:{38700 + SLOT_NUMBER}'),
                'secret_file': 'leaf-bridge/secret.txt', 'code_ttl_seconds': 4}))
            prepare(leaf=False)
            ok = check('LEAF-DISCORD-BRIDGE', 'final') and ok
            gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
            (EVIDENCE / 'final-bridge-logs-clean.log').write_text(f'exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
            ok = gate.returncode == 0 and ok
        elif mode == 'newbie':
            # New-player protection phases that need their own config or a restart in between (NEWBIE_PHASE).
            name = 'LEAF-SMP-NEWBIE-PROTECTION'
            def phase(p, label):
                ENV['NEWBIE_PHASE'] = p
                return check(name, label)
            prepare(protect=True, tweaks=CONFIG_TWEAKS['LEAF-SMP-NEWBIE-PROTECTION-EXPIRY'])
            ok = phase('expiry', 'newbie-expiry') and ok
            prepare(protect=True)
            ok = phase('restart-a', 'newbie-restart-a') and ok
            stop(); start()
            ok = phase('restart-b', 'newbie-restart-b') and ok
            gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
            (EVIDENCE / 'newbie-logs-clean.log').write_text(f'exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
            ok = gate.returncode == 0 and ok
        elif mode == 'keys':
            # POI keys, vaults, Autumn-only enchanting table, Summer netherite pool. The exclusive-reward datapack is
            # regenerated from config.toml and installed into the slot's world first (it is world state, which
            # prepare() leaves alone), then its content is checked statically.
            import json
            subprocess.run([sys.executable, str(REPO / 'tools/leaf/gen_poi_datapack.py'), '--config', str(REPO / 'mods-local/leafsmp/config.toml')], check=True)
            world = re.search(r'^name = "([^"]+)"', (SLOT / 'server.toml').read_text().split('[world]', 1)[1], re.M).group(1)
            dest = SLOT / world / 'datapacks/leafkeys'
            if dest.exists():
                shutil.rmtree(dest)
            (SLOT / world / 'datapacks').mkdir(exist_ok=True)
            shutil.copytree(REPO / 'mods-local/leafsmp/datapack/leafkeys', dest)
            data = dest / 'data/minecraft'
            tags = {n: json.loads((data / f'tags/enchantment/{n}.json').read_text())['values'] for n in ('non_treasure', 'treasure', 'in_enchanting_table')}
            ex = ['minecraft:lunge', 'minecraft:riptide', 'minecraft:swift_sneak', 'minecraft:soul_speed']
            static = [
                ('exclusive enchants out of non_treasure and treasure', not any(e in tags['non_treasure'] + tags['treasure'] for e in ex)),
                ('exclusive enchants listed for the enchanting table', all(e in tags['in_enchanting_table'] for e in ex)),
                ('enchanting_table recipe needs a barrier', 'minecraft:barrier' in (data / 'recipe/enchanting_table.json').read_text()),
                ('ancient_debris block drops nothing', json.loads((data / 'loot_table/blocks/ancient_debris.json').read_text())['pools'] == []),
                ('ancient debris worldgen cannot place debris', all('ancient_debris' not in (data / f'worldgen/feature/ore_ancient_debris_{k}.json').read_text() for k in ('large', 'small'))),
                ('no loot table still names netherite, debris, elytra or an exclusive enchant', not any(b in f.read_text() for f in (data / 'loot_table').rglob('*.json') for b in ex + ['netherite', 'ancient_debris', 'elytra'])),
            ]
            for label, good in static:
                print(('PASS ' if good else 'FAIL ') + 'datapack: ' + label, flush=True)
                ok = good and ok
            prepare()
            ok = check('LEAF-KEYS', os.environ.get('M4_LABEL', 'keys')) and ok
            gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
            (EVIDENCE / 'keys-logs-clean.log').write_text(f'exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
            ok = gate.returncode == 0 and ok
        elif mode == 'fun':
            # POI loot excitement (sound, particles, server-wide lines, all config-toggleable) and POI basics (LEAF-FUN.js):
            # main  = default config on the placeholder layout; off = the fun flags off; real = the slot-17 layout, i.e. the
            # hand-built POIs (Lunge at the Autumn table, waves, altar). The `real` phase writes into the hand-built POIs'
            # chunks and entities: back the world up first and restore it afterwards (the caller's job).
            subprocess.run([sys.executable, str(REPO / 'tools/leaf/gen_poi_datapack.py'), '--config', str(REPO / 'mods-local/leafsmp/config.toml')], check=True)
            world = re.search(r'^name = "([^"]+)"', (SLOT / 'server.toml').read_text().split('[world]', 1)[1], re.M).group(1)
            dest = SLOT / world / 'datapacks/leafkeys'
            if dest.exists():
                shutil.rmtree(dest)
            (SLOT / world / 'datapacks').mkdir(exist_ok=True)
            shutil.copytree(REPO / 'mods-local/leafsmp/datapack/leafkeys', dest)
            phases = os.environ.get('FUN_PHASES', 'main,off,real').split(',')
            def fun(phase):
                ENV['FUN_PHASE'] = phase
                tweaks = CONFIG_TWEAKS['LEAF-FUN-OFF'] if phase == 'off' else ()
                prepare(tweaks=tweaks)
                if phase == 'real':
                    stop()
                    shutil.copy2(REPO / 'mods-local/leafsmp/layouts/slot17-temples-layout.toml', SLOT / 'horizon-mods/.horizon-mod-data/leafsmp/temples-layout.toml')
                    ENV['FUN_LAYOUT'] = 'mods-local/leafsmp/layouts/slot17-temples-layout.toml'
                    start()
                else:
                    ENV.pop('FUN_LAYOUT', None)
                return check('LEAF-FUN', f'fun-{phase}')
            for phase in phases:
                ok = fun(phase) and ok
                gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
                with (EVIDENCE / 'fun-logs-clean.log').open('a') as log:
                    log.write(f'phase {phase}: exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
                ok = gate.returncode == 0 and ok
        elif mode == 'poi-mend':
            # POI self-repair on the slot-17 layout (LEAF-POI-MEND.js). Scratch slot only: the check griefs the hand-built POI
            # (setblock air + a creeper) and relies on the repair to put it back. Never run it on slot 17 or on a live copy.
            prepare(tweaks=CONFIG_TWEAKS['LEAF-POI-MEND'])
            stop()
            shutil.copy2(REPO / 'mods-local/leafsmp/layouts/slot17-temples-layout.toml', SLOT / 'horizon-mods/.horizon-mod-data/leafsmp/temples-layout.toml')
            ENV['FUN_LAYOUT'] = 'mods-local/leafsmp/layouts/slot17-temples-layout.toml'
            start()
            ok = check('LEAF-POI-MEND', os.environ.get('M4_LABEL', 'poi-mend')) and ok
            gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
            (EVIDENCE / 'poi-mend-logs-clean.log').write_text(f'exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
            ok = gate.returncode == 0 and ok
        elif mode == 'graves':
            # Death graves (LEAF-GRAVES.js, then a restart, then LEAF-GRAVES-RESTART.js) on the slot-17 layout. Scratch slot only.
            prepare(tweaks=CONFIG_TWEAKS['LEAF-GRAVES'])
            stop()
            shutil.copy2(REPO / 'mods-local/leafsmp/layouts/slot17-temples-layout.toml', SLOT / 'horizon-mods/.horizon-mod-data/leafsmp/temples-layout.toml')
            ENV['FUN_LAYOUT'] = 'mods-local/leafsmp/layouts/slot17-temples-layout.toml'
            start()
            ok = check('LEAF-GRAVES', os.environ.get('M4_LABEL', 'graves')) and ok
            if ok:
                stop(); start()
                ok = check('LEAF-GRAVES-RESTART', os.environ.get('M4_LABEL', 'graves')) and ok
            gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
            (EVIDENCE / 'graves-logs-clean.log').write_text(f'exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
            ok = gate.returncode == 0 and ok
        elif mode == 'autowaves':
            # Always-on Autumn waves + tiered loot chests with timed restock (LEAF-AUTO-WAVES.js) on the bundled placeholder layout.
            prepare(tweaks=CONFIG_TWEAKS['LEAF-AUTO-WAVES'], layout='mods-local/leafsmp/layouts/autowaves-test-layout.toml')
            ok = check('LEAF-AUTO-WAVES', os.environ.get('M4_LABEL', 'autowaves')) and ok
            # The chest labels are saved entities: after a real restart there must still be exactly one per chest.
            stop(); start()
            ok = check('LEAF-AUTO-LABELS-RESTART', os.environ.get('M4_LABEL', 'autowaves')) and ok
            gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
            (EVIDENCE / 'autowaves-logs-clean.log').write_text(f'exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
            ok = gate.returncode == 0 and ok
        elif mode == 'poiloop':
            # The Spring/Winter/Summer loops on the REAL builds (LEAF-POI-LOOP.js, one run per POI) in a scratch copy of the slot-17 world.
            # Unlike `prepare`, this keeps the world, the entities (chest labels), the snapshots and the state: only the config
            # (slot 17's, with short wave pauses) and the slot-17 layout are put in place. Scratch slot only.
            stop()
            src = Path(os.environ.get('POILOOP_CONFIG', Path.home() / 'pumpkin-e2e-17/horizon-mods/.horizon-mod-data/leafsmp/config.toml'))
            cfg = src.read_text()
            for pattern, repl, flags in [t for t in CONFIG_TWEAKS['LEAF-AUTO-WAVES'] if not t[0].startswith('^glow')]:
                cfg = re.sub(pattern, repl, cfg, flags=flags)
            cfg = re.sub(r'(\[newbie_protection\]\s*\nenabled = )true', r'\1false', cfg)
            data = SLOT / 'horizon-mods/.horizon-mod-data/leafsmp'
            (data / 'config.toml').write_text(cfg)
            shutil.copy2(REPO / 'mods-local/leafsmp/layouts/slot17-temples-layout.toml', data / 'temples-layout.toml')
            ENV['FUN_LAYOUT'] = 'mods-local/leafsmp/layouts/slot17-temples-layout.toml'
            start()
            for poi in os.environ.get('POIS', 'spring,winter,summer').split(','):
                ENV['POI'] = poi
                # The chest BLOCKS first, with only an exempt creative admin in the POI (the live Summer bug: labels but no chests).
                ok = check('LEAF-POI-CHESTBLOCKS', f'poiloop-{poi}') and ok
                if os.environ.get('POILOOP_SKIP_LOOP') != '1':
                    ok = check(f'LEAF-POI-LOOP', f'poiloop-{poi}') and ok
            gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
            (EVIDENCE / 'poiloop-logs-clean.log').write_text(f'exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
            ok = gate.returncode == 0 and ok
        elif mode == 'ranks':
            # Supporter ranks: home caps, store hook, charm discount, Ad rank (LEAF-RANKS.js). Not part of `smp`.
            prepare(tweaks=CONFIG_TWEAKS['LEAF-RANKS'])
            ok = check('LEAF-RANKS', os.environ.get('M4_LABEL', 'ranks')) and ok
            gate = subprocess.run(['./server.sh', 'logs-clean'], cwd=HARNESS, env=ENV, capture_output=True, text=True)
            (EVIDENCE / 'ranks-logs-clean.log').write_text(f'exit={gate.returncode}\n{gate.stdout}{gate.stderr}')
            ok = gate.returncode == 0 and ok
        elif mode == 'stop':
            pass
        elif mode == 'prepare':
            prepare()
        else:
            raise RuntimeError('usage: m4_checks.py smp|api|combat|keys|fun|poi-mend|graves|autowaves|ranks|l20|anti-seed|bridge|prepare|stop')
    finally:
        if mode != 'prepare':
            stop()
    sys.exit(0 if ok else 1)
