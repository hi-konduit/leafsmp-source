#!/usr/bin/env python3
"""Run engine directly, allowing unlimited time for its console stop/save."""
import os
import signal
import subprocess
import time


def main():
    stopping = False

    def stop(_signum, _frame):
        nonlocal stopping
        stopping = True

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)
    child = subprocess.Popen([
        '/opt/horizon/horizon-engine', '--resources', '/srv/horizon/resources',
        '--control-socket', '/srv/horizon/.horizon/engine.json', '--dedicated', '--nogui'],
        cwd='/srv/horizon', stdin=subprocess.PIPE, text=True, start_new_session=True,
        env={**os.environ, 'HORIZON_NO_AUDIO': '1'})
    sent = False
    while child.poll() is None:
        if stopping and not sent:
            try:
                child.stdin.write('stop\n')
                child.stdin.flush()
            except BrokenPipeError:
                pass
            sent = True
        time.sleep(0.2)
    return child.returncode


if __name__ == '__main__':
    raise SystemExit(main())
