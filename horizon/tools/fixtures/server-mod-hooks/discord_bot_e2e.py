#!/usr/bin/env python3
"""End-to-end test of the Discord bot against a test server (slot 17 or 18), in a temporary hidden channel pair.

Run under the test lock:
  E2E_SLOT=17 M4_ALLOWED_SLOTS=17 HORIZON_SERVER_BIN=<bin> BRIDGE_TEST_SECRET=<file> \
    tools/leaf/test.sh python3 tools/fixtures/server-mod-hooks/discord_bot_e2e.py

The bot runs on the laptop (scheduled task LeafBotTest with C:\\LeafBot\\config-test.json). Discord users cannot be
simulated with a bot token, so the test config has `test_prefix`: a bot message `<prefix>id|name|text` is handled as
if user `id` had written `text`, and `/command args` as that user's slash command.
"""
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
sys.path.insert(0, str(Path.home() / 'discord-redesign'))
import m4_checks as m  # noqa: E402
import dc  # noqa: E402

SSH = ['ssh', '-i', str(Path.home() / '.ssh/leaf-laptop'), '-o', 'ConnectTimeout=10', 'USER@LAPTOP_IP']
SCP = ['scp', '-i', str(Path.home() / '.ssh/leaf-laptop')]
BOT_ID = dc.api('GET', '/users/@me')['id']
G = dc.G
PREFIX = '!test:'
PORT = 38700 + m.SLOT_NUMBER
results = []


def check(name, ok, detail=''):
    results.append((name, bool(ok)))
    print(('PASS ' if ok else 'FAIL ') + name + ('' if ok else f'  {detail}'), flush=True)
    return ok


def ps(command):
    r = subprocess.run(SSH + [f'powershell -NoProfile -Command "{command}"'], capture_output=True, text=True, timeout=120)
    return r.stdout + r.stderr


def make_channel(name):
    allow = 1024 | 2048 | 16 | 8192 | 16384 | 65536  # view, send, manage channel, manage messages, embeds, history
    return dc.api('POST', f'/guilds/{G}/channels', {
        'name': name, 'type': 0, 'permission_overwrites': [
            {'id': G, 'type': 0, 'allow': '0', 'deny': '1024'},
            {'id': BOT_ID, 'type': 1, 'allow': str(allow), 'deny': '0'}]})['id']


def history(channel, limit=50):
    return dc.api('GET', f'/channels/{channel}/messages?limit={limit}')


def wait_for(fn, timeout=30, every=1.5):
    end = time.time() + timeout
    while time.time() < end:
        found = fn()
        if found:
            return found
        time.sleep(every)
    return None


def text_of(msg):
    parts = [msg.get('content', '')]
    for e in msg.get('embeds', []):
        parts.append(f"{(e.get('author') or {}).get('name', '')}: {e.get('description', '')}")
    return ' '.join(parts)


def chat_msg(channel, who, what):
    """A game chat line as Discord shows it: webhook message by `who`, or an embed authored by `who`."""
    def look():
        for msg in history(channel):
            if msg['author']['username'] == who and msg.get('content') == what:
                return msg
            for e in msg.get('embeds', []):
                if (e.get('author') or {}).get('name') == who and e.get('description') == what:
                    return msg
    return look


def contains(channel, needle):
    return lambda: next((x for x in history(channel) if needle in text_of(x)), None)


def say_as(channel, uid, name, text):
    return dc.api('POST', f'/channels/{channel}/messages', {'content': f'{PREFIX}{uid}|{name}|{text}'})


class Player:
    def __init__(self, name):
        env = dict(m.ENV, PLAYER=name)
        self.p = subprocess.Popen(['./node22.sh', 'bot/checks/DISCORD-E2E-PLAYER.js'], cwd=m.HARNESS, env=env, text=True,
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        self.lines = []
        import threading
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.p.stdout:
            self.lines.append(line.rstrip('\n'))

    def say(self, text):
        self.p.stdin.write(f'say {text}\n')
        self.p.stdin.flush()

    def saw(self, needle, timeout=15):
        return wait_for(lambda: next((l for l in self.lines if needle in l), None), timeout, 0.3)

    def quit(self):
        try:
            self.p.stdin.write('quit\n')
            self.p.stdin.flush()
            self.p.wait(timeout=20)
        except Exception:
            self.p.kill()


def main():
    secret = Path(os.environ['BRIDGE_TEST_SECRET']).read_text().strip()
    m.stop()
    slot = m.SLOT
    (slot / 'leaf-bridge').mkdir(exist_ok=True)
    (slot / 'leaf-bridge/secret.txt').write_text(secret)
    (slot / 'leaf-bridge/secret.txt').chmod(0o600)
    for f in ('links.json', 'censor.txt', 'block.txt'):
        (slot / 'leaf-bridge' / f).unlink(missing_ok=True)
    (slot / 'leaf-bridge.json').write_text(json.dumps({'bind': f'0.0.0.0:{PORT}', 'secret_file': 'leaf-bridge/secret.txt'}))
    chat = logs = None
    player = None
    try:
        m.prepare(leaf=False)
        chat = make_channel('leafbridge-e2e-chat')
        logs = make_channel('leafbridge-e2e-logs')
        cfg = {'guild_id': G, 'chat_channel_id': chat, 'log_channel_id': logs,
               'bridge_url': f'http://SERVER_IP:{PORT}', 'bridge_secret_file': 'C:\\LeafBot\\secrets\\bridge-test.secret',
               'token_file': 'C:\\LeafBot\\secrets\\token.txt', 'log_dir': 'C:\\LeafBot\\logs', 'log_name': 'bot-test.log',
               'state_file': 'C:\\LeafBot\\state-test.json', 'test_prefix': PREFIX, 'test_bot_ids': [int(BOT_ID)]}
        Path('/tmp/leafbot-config-test.json').write_text(json.dumps(cfg))
        subprocess.run(SCP + ['/tmp/leafbot-config-test.json', 'USER@LAPTOP_IP:C:/LeafBot/config-test.json'], check=True)
        ps(r"Remove-Item C:\LeafBot\state-test.json,C:\LeafBot\logs\bot-test.log -ErrorAction SilentlyContinue; "
           r"Unregister-ScheduledTask LeafBotTest -Confirm:$false -ErrorAction SilentlyContinue; "
           r"$a=New-ScheduledTaskAction -Execute C:\LeafBot\venv\Scripts\python.exe -Argument '-u bot.py C:\LeafBot\config-test.json' -WorkingDirectory C:\LeafBot; "
           r"Register-ScheduledTask LeafBotTest -Action $a -User SYSTEM -RunLevel Highest | Out-Null; Start-ScheduledTask LeafBotTest")
        ready = wait_for(lambda: 'logged in as' in ps(r"Get-Content C:\LeafBot\logs\bot-test.log -ErrorAction SilentlyContinue"), 90, 3)
        check('bot starts on the laptop and logs in', ready)
        names = {c['name'] for c in dc.api('GET', f'/applications/{BOT_ID}/guilds/{G}/commands')}
        check('slash commands registered (link, unlink, status, players)', {'link', 'unlink', 'status', 'players'} <= names, names)

        player = Player('HarnessBot')
        check('scripted player joins', player.saw('READY', 60))
        check('join shows in Discord', wait_for(contains(chat, '**HarnessBot** joined the game'), 40))
        player.say('hello class assassin')
        check('game chat reaches Discord as the player (name + text)', wait_for(chat_msg(chat, 'HarnessBot', 'hello class assassin'), 40))
        player.say('what the fuck assassin')
        check('game chat is masked on the way to Discord', wait_for(chat_msg(chat, 'HarnessBot', 'what the *** assassin'), 40))
        check('filter hit logged to the staff log channel', wait_for(contains(logs, 'Filter hit in game chat'), 30))
        check('raw word never reaches the bridge channel', not any('fuck' in text_of(x) for x in history(chat)))

        say_as(chat, '111', 'DiscordUser', 'hello from discord class assassin')
        check('Discord -> game shows [Discord] name: text', player.saw('[Discord] DiscordUser: hello from discord class assassin'))
        say_as(chat, '111', 'DiscordUser', 'well fuck this')
        check('Discord -> game masks words', player.saw('[Discord] DiscordUser: well *** this'))
        check('Discord filter hit logged for staff', wait_for(contains(logs, 'Filter hit in Discord'), 30))
        blocked = say_as(chat, '111', 'DiscordUser', 'you nigger')
        gone = wait_for(lambda: all(x['id'] != blocked['id'] for x in history(chat)), 30)
        check('block-list message is deleted from the bridge channel', gone)
        check('block-list message never reaches the game', not any('nigger' in l for l in player.lines))
        check('deleted message logged for staff', wait_for(contains(logs, 'deleted'), 30))

        player.say('/link')
        code = None
        got = player.saw('link code is', 15)
        if got:
            mt = re.search(r'link code is ([A-Z2-9]{6})', got)
            code = mt and mt.group(1)
        check('/link in game gives a 6-character code', code)
        say_as(chat, '777', 'LinkUser', f'/link {code}')
        check('/link <code> in Discord links the account', wait_for(contains(chat, 'Linked to Minecraft account **HarnessBot**'), 30))
        say_as(chat, '777', 'LinkUser', f'/link {code}')
        check('code cannot be used twice', wait_for(contains(chat, 'invalid or expired'), 30))
        say_as(chat, '777', 'LinkUser', 'linked hello')
        check('linked user appears with the Minecraft name in game', player.saw('[Discord] HarnessBot: linked hello'))
        say_as(chat, '777', 'LinkUser', '/players')
        check('/players lists the player with the linked Discord user', wait_for(contains(chat, '(<@777>)'), 30))
        say_as(chat, '777', 'LinkUser', '/status')
        check('/status says online', wait_for(contains(chat, 'Leaf SMP is online'), 30))
        say_as(chat, '777', 'LinkUser', '/unlink')
        check('/unlink in Discord', wait_for(contains(chat, 'Unlinked from **HarnessBot**'), 30))
        check('unlink logged for staff', wait_for(contains(logs, 'unlinked'), 30))

        player.say('/advancement revoke @s only minecraft:story/mine_stone')
        time.sleep(2)
        player.say('/advancement grant @s only minecraft:story/mine_stone')
        got_adv = wait_for(contains(chat, 'has made the advancement'), 40)
        check('advancement shows in Discord', got_adv, 'player saw: ' + ' | '.join(player.lines[-6:]))
        player.say('/kill @s')
        check('death message shows in Discord', wait_for(lambda: next((x for x in history(chat) if text_of(x).startswith('💀 HarnessBot')), None), 40))
        player.quit()
        check('leave shows in Discord', wait_for(contains(chat, '**HarnessBot** left the game'), 40))
        player = None

        m.stop()
        check('Server offline is posted when the server stops', wait_for(contains(chat, 'Server offline'), 90))
        m.start()
        check('Server online is posted when it is back (reconnect with backoff)', wait_for(contains(chat, 'Server online'), 180, 3))
    finally:
        if player:
            player.quit()
        ps(r"Stop-ScheduledTask LeafBotTest -ErrorAction SilentlyContinue; Unregister-ScheduledTask LeafBotTest -Confirm:$false -ErrorAction SilentlyContinue")
        for c in (chat, logs):
            if c:
                try:
                    dc.api('DELETE', f'/channels/{c}')
                except Exception as e:
                    print('could not delete temp channel', c, e)
        m.stop()
    failed = [n for n, ok in results if not ok]
    print(f'{len(results) - len(failed)}/{len(results)} passed')
    sys.exit(1 if failed else 0)


if __name__ == '__main__':
    main()
