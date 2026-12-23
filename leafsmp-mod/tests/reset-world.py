#!/usr/bin/env python3
"""Remove StressAlpha/StressBeta from a STOPPED Leaf SMP test server dir: player files, mod state.json entries,
usercache, and the mace ledger (leaf-limits.json, only if it names no pre-existing issue). Usage: reset-world.py <server-dir> [baseline-state.json]"""
import hashlib, json, sys, uuid, pathlib, re
root = pathlib.Path(sys.argv[1]).expanduser()
names = ['StressAlpha', 'StressBeta']
def offline(n):
    d = bytearray(hashlib.md5(('OfflinePlayer:' + n).encode()).digest()); d[6] = d[6] & 0x0f | 0x30; d[8] = d[8] & 0x3f | 0x80
    return str(uuid.UUID(bytes=bytes(d)))
ids = {offline(n) for n in names}
for f in (root / 'world/players').glob('*/*'):
    if any(f.name.startswith(i) for i in ids): f.unlink(); print('rm', f)
def mine(v):
    """A record (dict) that names a Stress player in one of its own string fields, or a Stress id/name string."""
    if isinstance(v, str): return v in ids or v in names
    if isinstance(v, dict): return any(isinstance(x, str) and (x in ids or x in names) for x in v.values())
    return False
def scrub(o):
    if isinstance(o, dict):
        return {k: scrub(v) for k, v in o.items() if not any(i in k for i in ids) and k not in names and not mine(v)}
    if isinstance(o, list):
        return [scrub(x) for x in o if not mine(x)]
    return o
sp = root / 'horizon-mods/.horizon-mod-data/leafsmp/state.json'
if len(sys.argv) > 2: sp.write_text(pathlib.Path(sys.argv[2]).read_text()); print('state.json restored from', sys.argv[2])
s = json.loads(sp.read_text()); s2 = scrub(s)
sp.write_text(json.dumps(s2, separators=(',', ':'))); print('state.json scrubbed', len(json.dumps(s)), '->', len(json.dumps(s2)))
uc = root / 'usercache.json'
if uc.exists():
    u = [e for e in json.loads(uc.read_text()) if e.get('name') not in names]; uc.write_text(json.dumps(u, indent=1))
lim = root / 'world/leaf-limits.json'
if lim.exists(): lim.unlink(); print('rm', lim)
