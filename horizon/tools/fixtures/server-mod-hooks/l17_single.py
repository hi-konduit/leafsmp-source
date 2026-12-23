#!/usr/bin/env python3
"""L17: one illegal bot per movement check, each with ONLY that check on setback.

Needs the same env as m4_checks.py (E2E_SLOT, M4_ALLOWED_SLOTS, M4_REPO, HORIZON_SERVER_BIN,
M4_EVIDENCE, M4_LABEL). Optional L17_ONLY=timer,speed limits the run. For each check the slot's
server.toml gets an [anticheat] section with every movement key "log" except that one, the server
restarts, the bot runs, and the server log must show the check's own action=Setback line and no
other check's. Run it through tools/leaf/test.sh. server.toml is restored afterwards.
"""
import os, re, shutil, sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
import m4_checks as m

KEYS = ['timer', 'phase', 'click_tp', 'no_fall', 'flight', 'speed', 'spider', 'jesus', 'step', 'elytra', 'vehicle', 'anti_knockback']
# check key -> (bot, server-log regex that must show action=Setback, or None when the effect is not logged)
CASES = {
    'timer': ('L17-TIMER', r'\] \S+ timer .*action=Setback'),
    'speed': ('L17-SPEED', r'\] \S+ speed .*action=Setback'),
    'click_tp': ('L17-CLICK-TP', r'\] \S+ click_tp .*action=Setback'),
    'flight': ('L17-FLIGHT', r'\] \S+ flight hover .*action=Setback'),
    'spider': ('L17-SPIDER', r'\] \S+ spider .*action=Setback'),
    'step': ('L17-STEP', r'\] \S+ step .*action=Setback'),
    'elytra': ('L17-ELYTRA', r'\] \S+ elytra .*action=Setback'),
    'jesus': ('L17-JESUS', r'\] \S+ jesus .*action=Setback'),
    'vehicle': ('L17-VEHICLE', r'\] \S+ vehicle (hover|climb|speed)\b.*action=Setback'),
    'no_fall': ('L17-NOFALL-DAMAGE', None),
    'phase': ('L17-PHASE', r'\] \S+ phase .*action=Setback'),
}
TOML = m.SLOT / 'server.toml'

def configure(**values):
    text = TOML.read_text()
    text = re.sub(r'\n\[anticheat\].*?(?=\n\[|\Z)', '', text, flags=re.S)
    bin_dir = Path(os.environ['HORIZON_SERVER_BIN']).parent
    text = re.sub(r'(?m)^path = ".*horizon-client"', f'path = "{bin_dir}/horizon-client"', text)
    body = ''.join(f'{k} = "{values.get(k, "log")}"\n' for k in KEYS)
    TOML.write_text(text.rstrip('\n') + '\n\n[anticheat]\n' + body)

def run(label, bot, key_values, must, forbid_setback_of=()):
    configure(**key_values)
    m.prepare(leaf=False)
    ok = m.check(bot, label)
    log = (m.SLOT / 'logs/latest.log').read_text()
    (m.EVIDENCE / f'{label}-{bot}-server.log').write_text(log)
    setbacks = [l for l in log.splitlines() if '[anticheat]' in l and 'action=Setback' in l]
    if must and not any(re.search(must, l) for l in setbacks):
        print(f'{bot}: server log has no matching setback line ({must})', flush=True); ok = False
    others = [l for l in setbacks if must and not re.search(must, l)]
    if others:
        print(f'{bot}: other setback lines: {others[:3]}', flush=True); ok = False
    print(f'{bot}: {"PASS" if ok else "FAIL"} ({len(setbacks)} setback lines)', flush=True)
    return ok

if __name__ == '__main__':
    m.EVIDENCE.mkdir(parents=True, exist_ok=True)
    m.install_checks()
    backup = m.EVIDENCE / 'l17-single-server-before.toml'
    shutil.copy2(TOML, backup)
    label = os.environ.get('M4_LABEL', 'l17-single')
    only = [k for k in os.environ.get('L17_ONLY', '').split(',') if k]
    ok = True
    try:
        if os.environ.get('L17_LEGAL'):
            # Legal play with every movement check on setback: no anticheat setback line may appear.
            configure(**{k: 'setback' for k in KEYS})
            m.prepare(leaf=False)
            good = m.check(os.environ.get('L17_LEGAL_BOT', 'L17-LEGAL'), label)
            log = (m.SLOT / 'logs/latest.log').read_text()
            (m.EVIDENCE / f'{label}-L17-LEGAL-server.log').write_text(log)
            bad = [l for l in log.splitlines() if '[anticheat]' in l and 'action=Setback' in l]
            for l in bad[:20]:
                print('LEGAL setback line:', l, flush=True)
            print(f'L17-LEGAL: {"PASS" if good and not bad else "FAIL"} ({len(bad)} setback lines)', flush=True)
            sys.exit(0 if good and not bad else 1)
        for key, (bot, must) in CASES.items():
            if only and key not in only and 'bedrock' not in only:
                continue
            if only and key not in only:
                continue
            ok = run(label, bot, {key: 'setback'}, must) and ok
        if not only or 'bedrock' in only:
            # Geyser brand: the same illegal moves, with speed and click_tp on setback, are only logged.
            configure(speed='setback', click_tp='setback')
            m.prepare(leaf=False)
            good = m.check('L17-BEDROCK', label)
            log = (m.SLOT / 'logs/latest.log').read_text()
            (m.EVIDENCE / f'{label}-L17-BEDROCK-server.log').write_text(log)
            logged = [l for l in log.splitlines() if re.search(r'\] \S+ (speed|click_tp) .*action=Log', l)]
            bad = [l for l in log.splitlines() if '[anticheat]' in l and 'action=Setback' in l]
            if len(logged) < 2 or bad:
                print(f'L17-BEDROCK: logged={len(logged)} setbacks={bad[:2]}', flush=True); good = False
            print(f'L17-BEDROCK: {"PASS" if good else "FAIL"}', flush=True)
            ok = good and ok
    finally:
        shutil.copy2(backup, TOML)
        m.stop()
    sys.exit(0 if ok else 1)
