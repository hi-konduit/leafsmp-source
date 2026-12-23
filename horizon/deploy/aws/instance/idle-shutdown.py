#!/usr/bin/env python3
"""One timer tick. Missing/bad status resets idle time; never assume zero."""
import fcntl
import json
import math
from pathlib import Path
import socket
import subprocess
import time

PROXIES = ['geyser.service', 'viaproxy.service', 'velocity.service']


def player_count():
    endpoint = json.loads(Path('/srv/horizon/.horizon/engine.json').read_text())
    with socket.create_connection(('127.0.0.1', int(endpoint['port'])), timeout=5) as connection:
        with connection.makefile('rwb') as stream:
            def ask(line):
                stream.write((line + '\n').encode())
                stream.flush()
                value = stream.readline(1024 * 1024)
                if not value.endswith(b'\n'):
                    raise ValueError('missing or oversized status')
                return json.loads(value)
            if ask('auth ' + endpoint['token']).get('ok') is not True:
                raise ValueError('control authentication failed')
            status = ask('server-status')
            players = status.get('players')
            if not isinstance(players, list):
                raise ValueError('player list unavailable')
            return len(players)


def empty_since(previous, count, now):
    if count != 0 or not math.isfinite(previous) or previous > now:
        return None
    return previous if previous > 0 else now


def shutdown_due(since, now):
    return now - since >= 900


def command(*args):
    return subprocess.run(['systemctl', *args], check=True, capture_output=True, text=True).stdout.strip()


def shutdown(count=player_count, run=command):
    # Close admission first, then check again. A late player cancels shutdown.
    run('stop', *PROXIES)
    try:
        if count() != 0:
            run('start', *reversed(PROXIES))
            return False
    except Exception:
        run('start', *reversed(PROXIES))
        raise
    # This blocks until the engine exits, with no timeout or SIGKILL in our unit.
    run('stop', 'horizon.service')
    result = run('show', 'horizon.service', '--property=Result', '--value')
    code = run('show', 'horizon.service', '--property=ExecMainStatus', '--value')
    if result != 'success' or code != '0':
        raise RuntimeError('engine did not exit cleanly; leaving instance running')
    run('poweroff')  # EC2 instance-initiated shutdown behavior MUST be stop.
    return True


def main():
    state = Path('/run/horizon-idle')
    state.mkdir(mode=0o700, exist_ok=True)
    with (state / 'lock').open('w') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        saved = state / 'since'
        try:
            previous = float(saved.read_text()) if saved.exists() else 0
            now = time.monotonic()
            since = empty_since(previous, player_count(), now)
            if since is None:
                saved.unlink(missing_ok=True)
            else:
                saved.write_text(str(since))
                if shutdown_due(since, now):
                    saved.unlink(missing_ok=True)
                    shutdown()
        except Exception as error:
            saved.unlink(missing_ok=True)
            print(f'Idle stop cancelled: {type(error).__name__}', flush=True)
            return 1
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
