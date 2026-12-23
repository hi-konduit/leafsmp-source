"""Leaf SMP Discord bot: a chat bridge, account linking and a word filter for the Leaf Minecraft server.

Talks to the server's bridge API (see crates/horizon-client/src/lan/bridge). Config: config.json beside this file
(or the file named by LEAFBOT_CONFIG). The Discord token and the bridge secret are read from files named in the
config and are never logged.
"""
import asyncio
import configparser
import json
import logging
import logging.handlers
import os
import re
import sys
import time
from pathlib import Path

import aiohttp
import boto3
import botocore.config
import botocore.exceptions
import discord
from discord import app_commands

ROOT = Path(__file__).resolve().parent
CONFIG_PATH = Path(sys.argv[1] if len(sys.argv) > 1 else os.environ.get('LEAFBOT_CONFIG', ROOT / 'config.json'))
CFG = json.loads(CONFIG_PATH.read_text(encoding='utf-8'))
LOG_DIR = Path(CFG.get('log_dir', ROOT / 'logs'))
STATE_PATH = Path(CFG.get('state_file', ROOT / 'state.json'))
MAX_GAME_TEXT = 256
WEBHOOK_NAME = 'Leaf SMP Bridge'

log = logging.getLogger('leafbot')


def setup_logging():
    LOG_DIR.mkdir(parents=True, exist_ok=True)
    handler = logging.handlers.RotatingFileHandler(LOG_DIR / CFG.get('log_name', 'bot.log'), maxBytes=2_000_000,
                                                   backupCount=5, encoding='utf-8')
    fmt = logging.Formatter('%(asctime)s %(levelname)s %(name)s: %(message)s')
    handler.setFormatter(fmt)
    root = logging.getLogger()
    root.setLevel(logging.INFO)
    root.addHandler(handler)
    if sys.stderr and sys.stderr.isatty():
        console = logging.StreamHandler()
        console.setFormatter(fmt)
        root.addHandler(console)
    logging.getLogger('discord.http').setLevel(logging.WARNING)


def read_secret(path):
    return Path(path).read_text(encoding='utf-8').strip()


MENTION_RE = re.compile(r'<(?:@[!&]?|#)\d+>|@(?:everyone|here)', re.I)
EMOJI_RE = re.compile(r'<a?:(\w+):\d+>')


def game_text(content, has_attachment=False):
    """A Discord message as one line of game chat: mentions stripped, emoji as :name:, length limited."""
    text = MENTION_RE.sub('', content)
    text = EMOJI_RE.sub(r':\1:', text)
    text = re.sub(r'\s+', ' ', text).strip()
    if has_attachment:
        text = (text + ' [attachment]').strip()
    if len(text) > MAX_GAME_TEXT:
        text = text[:MAX_GAME_TEXT - 1] + '…'
    return text


def head_url(name):
    return f'https://mc-heads.net/avatar/{name}/128'


def webhook_name(name):
    """Webhook usernames may not contain 'discord' or 'clyde' and must be 1 to 80 characters."""
    name = re.sub('(?i)discord', 'Disc0rd', name)
    name = re.sub('(?i)clyde', 'Cly de', name)
    return name[:80] or 'Player'


class Bridge:
    """The server's bridge API."""

    def __init__(self, url, secret):
        self.url = url.rstrip('/')
        self.headers = {'Authorization': f'Bearer {secret}'}
        self.session = None

    async def open(self):
        self.session = aiohttp.ClientSession(headers=self.headers)

    async def close(self):
        if self.session:
            await self.session.close()

    async def call(self, method, path, body=None, timeout=10, **params):
        async with self.session.request(method, self.url + path, json=body, params=params or None,
                                        timeout=aiohttp.ClientTimeout(total=timeout)) as r:
            data = await r.json(content_type=None)
            return r.status, data


class Ec2:
    """Start-only access to the game server's EC2 instance (the IAM user may only StartInstances/DescribeInstances)."""

    def __init__(self, cfg):
        cp = configparser.ConfigParser()
        if not cp.read(cfg['aws_credentials_file'], encoding='utf-8'):
            raise FileNotFoundError(cfg['aws_credentials_file'])
        sec = cp[cfg.get('aws_profile', 'leaf-bot')]
        self.instance_id = cfg['ec2_instance_id']
        self.client = boto3.client(
            'ec2', region_name=cfg.get('aws_region', 'us-west-1'),
            aws_access_key_id=sec['aws_access_key_id'], aws_secret_access_key=sec['aws_secret_access_key'],
            config=botocore.config.Config(connect_timeout=5, read_timeout=15, retries={'max_attempts': 2}))

    def _state(self):
        r = self.client.describe_instances(InstanceIds=[self.instance_id])
        return r['Reservations'][0]['Instances'][0]['State']['Name']

    def _start(self, dry_run):
        self.client.start_instances(InstanceIds=[self.instance_id], DryRun=dry_run)

    async def state(self):
        return await asyncio.to_thread(self._state)

    async def start(self, dry_run=False):
        await asyncio.to_thread(self._start, dry_run)


START_COOLDOWN = 120      # seconds per user
START_TIMEOUT = 600       # how long one click watches the boot
REFRESH_EVERY = 60


class StartView(discord.ui.View):
    def __init__(self, panel):
        super().__init__(timeout=None)
        self.panel = panel

    @discord.ui.button(label='Start server', style=discord.ButtonStyle.success, emoji='▶️',
                       custom_id='leaf:start-server')
    async def start(self, inter: discord.Interaction, button: discord.ui.Button):
        await self.panel.on_click(inter)


class StartPanel:
    """The #start-server channel: one persistent message with a Start button and a live state line."""

    def __init__(self, bot, ec2):
        self.bot, self.ec2 = bot, ec2
        self.lock = asyncio.Lock()
        self.cool = {}
        self.channel = None
        self.message_id = None
        self.task = None
        self.ready = False
        self.addr = CFG.get('server_address', 'example.invalid')

    # ---- state -----------------------------------------------------------------------------------------
    async def bridge_up(self):
        try:
            st, _ = await self.bot.bridge.call('GET', '/v1/status', timeout=5)
            return st == 200
        except Exception:
            return False

    async def probe(self):
        """(EC2 state, whether the game answers on the bridge)."""
        state = await self.ec2.state()
        return state, (await self.bridge_up() if state == 'running' else False)

    @staticmethod
    def kind(state, up):
        if state == 'running' and up:
            return 'online'
        if state in ('pending', 'running'):
            return 'starting'
        if state in ('stopping', 'shutting-down'):
            return 'stopping'
        return 'offline'

    def text(self, state, up, note=''):
        kind = self.kind(state, up)
        if kind == 'online':
            body = f'🟢 **Server is online!** `{self.addr}`'
        elif kind == 'starting':
            detail = 'running, loading the game' if state == 'running' else state
            body = f'🟡 **Starting...** ({detail}) This takes a minute or two.'
        elif kind == 'stopping':
            body = '🟠 **Server is shutting down.** Wait a minute, then press the button.'
        else:
            body = ('🔴 **Server is offline.** It powers itself off when nobody is playing. '
                    'Press the button to start it.')
        if note:
            body = f'{note}\n{body}'
        return f'{body}\n-# State updated <t:{int(time.time())}:R>'

    # ---- the message -----------------------------------------------------------------------------------
    async def setup(self):
        bot = self.bot
        guild = bot.get_guild(bot.guild_id)
        if not guild:
            raise RuntimeError('guild not found')
        name = CFG.get('start_channel_name', 'start-server')
        ch = guild.get_channel(bot.state.get('start_channel_id', 0)) or discord.utils.get(guild.text_channels, name=name)
        if not ch:
            everyone = discord.PermissionOverwrite(
                view_channel=True, read_message_history=True, send_messages=False, add_reactions=False,
                create_public_threads=False, create_private_threads=False, send_messages_in_threads=False)
            me = discord.PermissionOverwrite(view_channel=True, send_messages=True, embed_links=True,
                                             read_message_history=True)
            chat = bot.chat_channel()
            ch = await guild.create_text_channel(
                name, category=chat.category if chat else None, overwrites={guild.default_role: everyone, guild.me: me},
                topic='Press the button to wake the Leaf SMP server. It powers off when nobody is playing.',
                reason='Leaf start button')
            log.info('created #%s (%s)', name, ch.id)
        self.channel = ch
        msg = None
        mid = bot.state.get('start_message_id')
        if mid:
            try:
                msg = await ch.fetch_message(mid)
            except discord.NotFound:
                msg = None
        if not msg:
            async for m in ch.history(limit=25):
                if m.author.id == bot.user.id:
                    msg = m
                    break
        text = await self.current_text()
        if msg:
            await msg.edit(content=text, view=StartView(self))
        else:
            msg = await ch.send(text, view=StartView(self), allowed_mentions=discord.AllowedMentions.none())
        self.message_id = msg.id
        bot.state.update(start_channel_id=ch.id, start_message_id=msg.id)
        bot.save_state()
        self.ready = True
        log.info('start panel ready: channel %s message %s', ch.id, msg.id)

    async def current_text(self):
        try:
            return self.text(*(await self.probe()))
        except Exception as e:
            log.warning('cannot read EC2 state: %s', type(e).__name__)
            return '⚪ **Server state unknown.** You can still press the button.'

    async def show(self, text):
        if not self.ready:
            return
        try:
            await self.channel.get_partial_message(self.message_id).edit(
                content=text, view=StartView(self), allowed_mentions=discord.AllowedMentions.none())
        except discord.NotFound:
            log.warning('start message was deleted; recreating')
            try:
                await self.setup()
            except Exception:
                log.exception('cannot recreate start message')
        except discord.HTTPException as e:
            log.warning('cannot edit start message: %s', e)

    async def refresh_loop(self):
        """Every minute, show the current state (skipped while a click is watching a boot)."""
        while True:
            await asyncio.sleep(REFRESH_EVERY)
            try:
                if not self.lock.locked():
                    await self.show(await self.current_text())
            except asyncio.CancelledError:
                raise
            except Exception:
                log.exception('start panel refresh failed')

    # ---- the button ------------------------------------------------------------------------------------
    async def on_click(self, inter):
        await inter.response.defer(ephemeral=True, thinking=True)
        send = lambda t: inter.followup.send(t, ephemeral=True, allowed_mentions=discord.AllowedMentions.none())
        uid, now = inter.user.id, time.monotonic()
        if self.lock.locked():
            return await send('Someone already pressed the button. The server is starting; watch this channel.')
        wait = self.cool.get(uid, 0) - now
        if wait > 0:
            return await send(f'Please wait {int(wait) + 1}s before pressing again.')
        self.cool = {u: t for u, t in self.cool.items() if t > now}
        self.cool[uid] = now + START_COOLDOWN
        async with self.lock:
            try:
                await self.run_start(inter, send)
            except Exception:
                log.exception('start failed')
                await send('Something went wrong while starting the server. Try again in a few minutes.')

    async def run_start(self, inter, send):
        uid = inter.user.id
        try:
            state, up = await self.probe()
        except Exception as e:
            log.warning('describe failed: %s', type(e).__name__)
            self.cool.pop(uid, None)
            return await send('Could not reach AWS to check the server. Try again shortly.')
        kind = self.kind(state, up)
        if kind == 'online':
            await self.show(self.text(state, up, '✅ **Server is already online**'))
            return await send('Server is already online: ' + self.addr)
        if kind == 'stopping':
            self.cool.pop(uid, None)
            return await send('The server is shutting down. Wait a minute or two, then press the button again.')
        if state not in ('pending', 'running', 'stopped'):
            self.cool.pop(uid, None)
            return await send(f'The server is in state "{state}" and cannot be started from here. Ask staff.')
        if state == 'stopped':
            try:
                await self.ec2.start()
            except botocore.exceptions.ClientError as e:
                code = e.response.get('Error', {}).get('Code')
                if code != 'IncorrectInstanceState':
                    log.error('StartInstances failed: %s', code)
                    self.cool.pop(uid, None)
                    return await send(f'AWS refused to start the server ({code}). Ask staff.')
            await self.bot.staff_log(f'▶️ Start button pressed by <@{uid}>; EC2 StartInstances sent.')
            await send('Starting the server... the message in this channel will update.')
            state = 'pending'
        else:
            await send('The server is already starting. Watch this channel.')
        await self.watch(state)

    async def watch(self, state):
        t0 = time.monotonic()
        last = None
        while time.monotonic() - t0 < START_TIMEOUT:
            try:
                state, up = await self.probe()
            except Exception as e:
                log.warning('describe failed while watching: %s', type(e).__name__)
                await asyncio.sleep(5)
                continue
            if state == 'stopped' and time.monotonic() - t0 < 45:
                state = 'pending'  # EC2 can lag behind StartInstances for a moment
            text = self.text(state, up)
            body = text.split('\n-#')[0]
            if body != last:
                last = body
                await self.show(text)
            if self.kind(state, up) == 'online':
                return
            if self.kind(state, up) in ('offline', 'stopping'):
                return
            await asyncio.sleep(5)
        await self.show('🟡 **Still starting...** this is taking longer than usual. Check back in a few minutes.\n'
                        f'-# State updated <t:{int(time.time())}:R>')


SEASON_EMOJI = {'spring': '\U0001F338', 'summer': '☀️', 'fall': '\U0001F342', 'winter': '❄️'}
BULLET = '\u2022'
DONE = '\u2705'
SEASON_ORDER = ['spring', 'summer', 'fall', 'winter']


def span_text(seconds):
    seconds = max(int(seconds), 0)
    h, rem = divmod(seconds, 3600)
    m, sec = divmod(rem, 60)
    return f'{h}h {m}m' if h else (f'{m}m {sec}s' if m else f'{sec}s')


def clip(text, limit=1000):
    return text if len(text) <= limit else text[:limit - 1] + '…'


def feed_embed(feed, online_count=None, stale_since=None):
    """The seasons message: players by season, altars, temples, this week's challenges."""
    esc = discord.utils.escape_markdown
    emb = discord.Embed(title='\U0001F343 Leaf SMP — Seasons', colour=0x55AA55)
    head = f"Week {feed.get('week', '?')}"
    if online_count is not None:
        head += f' · {online_count} online'
    emb.description = head
    by_season = {}
    for p in feed.get('players', []):
        by_season.setdefault(p.get('season') or 'none', []).append(p)
    lines = []
    for season in SEASON_ORDER + ['none']:
        ps = by_season.get(season)
        if not ps:
            continue
        names = ', '.join((f"**{esc(p['name'])}**" if p.get('online') else esc(p['name']))
                          for p in sorted(ps, key=lambda p: p['name'].lower()))
        label = 'No season yet' if season == 'none' else season.capitalize()
        lines.append(f"{SEASON_EMOJI.get(season, '•')} **{label}** ({len(ps)}): {names}")
    emb.add_field(name='Players by season (bold = online)', value=clip('\n'.join(lines) or 'Nobody has a season yet.'),
                  inline=False)
    altars = []
    for a in feed.get('altars', []):
        where = f"{a['x']}, {a['y']}, {a['z']} ({a['dimension'].replace('minecraft:', '')})"
        altars.append(f"{SEASON_EMOJI.get(a['season'], '')} **{a['season'].capitalize()}** altar at `{where}` — "
                      f"{span_text(a['remaining_s'])} left")
    emb.add_field(name='Altars', value=clip('\n'.join(altars) or 'No altar is active right now.'), inline=False)
    temples = []
    for t in feed.get('temples', []):
        guardian = str(t.get('guardian', '')).replace('minecraft:', '').replace('_', ' ')
        temples.append(f"{SEASON_EMOJI.get(t['season'], '')} **{t['season'].capitalize()}** temple at "
                       f"`{t['x']}, {t['y']}, {t['z']}` — guardian: {guardian}, "
                       f"respawns every {span_text(t['respawn_s'])}")
    if temples:
        temples.append('*Live guardian alive/dead status is not tracked by the server.*')
    emb.add_field(name='Temples', value=clip('\n'.join(temples) or 'Temples are off.'), inline=False)
    ch = []
    for c in feed.get('challenges', []):
        ch.append(f"• **{c['name']}** — {c['desc']} ({c['goal']:,})")
    reward = feed.get('shards_per_challenge', 1)
    emb.add_field(name=f"This week's challenges (+{reward} shard each)", value=clip('\n'.join(ch) or 'None this week.'),
                  inline=False)
    if stale_since:
        emb.set_footer(text='Server is asleep — showing the last known data')
        emb.timestamp = discord.utils.utcnow().fromtimestamp(stale_since, tz=__import__('datetime').timezone.utc)
    else:
        emb.set_footer(text='Updates automatically')
        emb.timestamp = discord.utils.utcnow()
    return emb


class SeasonsFeed:
    """The seasons channel: one auto-edited message, and a channel nobody but the bot can post in."""

    def __init__(self, bot):
        self.bot = bot
        self.channel = None
        self.message_id = None
        self.last_key = None
        self.task = None

    def find_channel(self, guild):
        cid = CFG.get('seasons_channel_id')
        if cid:
            return guild.get_channel(int(cid))
        name = CFG.get('seasons_channel_name', 'seasons')
        ch = discord.utils.get(guild.text_channels, name=name)
        if not ch:
            cands = [c for c in guild.text_channels if 'season' in c.name.lower()]
            if len(cands) == 1:
                ch = cands[0]
            else:
                log.warning('seasons channel not found; text channels: %s',
                            ', '.join(c.name for c in guild.text_channels))
        return ch

    async def lock_channel(self, ch, guild):
        """Read-only for @everyone (no messages, threads or reactions); the bot keeps posting. Nothing else changes."""
        me = guild.me
        mine = ch.overwrites_for(me)
        mine.update(view_channel=True, send_messages=True, embed_links=True, read_message_history=True)
        await ch.set_permissions(me, overwrite=mine, reason='Leaf seasons feed: bot posts here')
        ev = ch.overwrites_for(guild.default_role)
        ev.update(send_messages=False, create_public_threads=False, create_private_threads=False,
                  add_reactions=False, send_messages_in_threads=False)
        await ch.set_permissions(guild.default_role, overwrite=ev, reason='Leaf seasons feed: read-only')
        log.info('seasons channel #%s locked read-only for @everyone', ch.name)

    async def setup(self):
        bot = self.bot
        guild = bot.get_guild(bot.guild_id)
        ch = self.find_channel(guild) if guild else None
        if not ch:
            await bot.staff_log('⚠️ Seasons feed: channel not found (set `seasons_channel_id` in config.json).')
            return False
        self.channel = ch
        try:
            await self.lock_channel(ch, guild)
        except discord.Forbidden:
            log.warning('cannot set seasons channel permissions (Manage Channels / Manage Roles needed)')
            await bot.staff_log('⚠️ Seasons feed: the bot cannot change #%s permissions (needs Manage Channels).' % ch.name)
        except discord.HTTPException as e:
            log.warning('seasons permissions failed: %s', e)
        mid = bot.state.get('seasons_message_id')
        msg = None
        if mid:
            try:
                msg = await ch.fetch_message(mid)
            except discord.NotFound:
                msg = None
        if not msg:
            async for m in ch.history(limit=25):
                if m.author.id == bot.user.id:
                    msg = m
                    break
        self.message_id = msg.id if msg else None
        return True

    async def fetch(self):
        st, data = await self.bot.bridge.call('GET', '/v1/leaf/feed', timeout=8)
        if st != 200:
            raise RuntimeError(f'feed status {st}')
        return data

    async def refresh(self):
        if not self.channel:
            return
        bot = self.bot
        cache = bot.state.get('seasons_cache')
        try:
            feed = await self.fetch()
            bot.state['seasons_cache'] = feed
            bot.state['seasons_cache_at'] = int(time.time())
            emb = feed_embed(feed, online_count=len(bot.players) if bot.online else None)
            key = json.dumps({k: v for k, v in feed.items() if k != 'updated'}, sort_keys=True) + str(len(bot.players))
        except Exception as e:
            if not cache:
                log.warning('seasons feed unavailable: %r', e)
                return
            emb = feed_embed(cache, stale_since=bot.state.get('seasons_cache_at'))
            key = 'stale:' + str(bot.state.get('seasons_cache_at'))
        if key == self.last_key and self.message_id:
            return
        try:
            if self.message_id:
                try:
                    await self.channel.get_partial_message(self.message_id).edit(
                        content=None, embed=emb, allowed_mentions=discord.AllowedMentions.none())
                except discord.NotFound:
                    self.message_id = None
            if not self.message_id:
                m = await self.channel.send(embed=emb, allowed_mentions=discord.AllowedMentions.none())
                self.message_id = m.id
            bot.state['seasons_message_id'] = self.message_id
            bot.save_state()
            self.last_key = key
        except discord.HTTPException as e:
            log.warning('cannot update seasons message: %s', e)

    async def loop(self):
        while True:
            try:
                await self.refresh()
            except asyncio.CancelledError:
                raise
            except Exception:
                log.exception('seasons refresh failed')
            await asyncio.sleep(CFG.get('seasons_refresh_seconds', 60))


class LeafBot(discord.Client):
    def __init__(self, intents, content_intent):
        super().__init__(intents=intents)
        self.content_intent = content_intent
        self.tree = app_commands.CommandTree(self)
        self.bridge = Bridge(CFG['bridge_url'], read_secret(CFG['bridge_secret_file']))
        self.state = self.load_state()
        self.online = None
        self.players = []
        self.webhook = None
        self.webhook_checked = 0.0
        self.loop_task = None
        self.panel = None
        self.panel_tasks = []
        self.seasons = None
        self.role_warned = False
        self.warned_content = False
        self.guild_id = int(CFG['guild_id'])
        self.chat_id = int(CFG['chat_channel_id'])
        self.logs_id = int(CFG['log_channel_id']) if CFG.get('log_channel_id') else None
        self.register_commands()

    # ---- state -----------------------------------------------------------------------------------------
    def load_state(self):
        try:
            return json.loads(STATE_PATH.read_text(encoding='utf-8'))
        except (OSError, ValueError):
            return {}

    def save_state(self):
        tmp = STATE_PATH.with_suffix('.tmp')
        tmp.write_text(json.dumps(self.state), encoding='utf-8')
        os.replace(tmp, STATE_PATH)

    # ---- channels ----------------------------------------------------------------------------------------
    def chat_channel(self):
        return self.get_channel(self.chat_id)

    async def staff_log(self, text):
        log.info('staff-log: %s', text)
        if not self.logs_id:
            return
        ch = self.get_channel(self.logs_id)
        if ch:
            try:
                await ch.send(text[:1900], allowed_mentions=discord.AllowedMentions.none())
            except discord.HTTPException as e:
                log.warning('cannot write to bot-logs: %s', e)

    async def say_in_chat(self, text, **kw):
        ch = self.chat_channel()
        if ch:
            try:
                await ch.send(text[:1900], allowed_mentions=discord.AllowedMentions.none(), **kw)
            except discord.HTTPException as e:
                log.warning('chat post failed: %s', e)

    async def ensure_webhook(self):
        """The bridge channel's webhook, or None when the bot may not manage webhooks (then embeds are used)."""
        if self.webhook or time.time() - self.webhook_checked < 600:
            return self.webhook
        self.webhook_checked = time.time()
        ch = self.chat_channel()
        if not ch:
            return None
        try:
            for w in await ch.webhooks():
                if w.name == WEBHOOK_NAME and w.token:
                    self.webhook = w
                    break
            else:
                self.webhook = await ch.create_webhook(name=WEBHOOK_NAME)
            log.info('using webhook %s', self.webhook.id)
        except discord.Forbidden:
            log.warning('bot lacks Manage Webhooks: posting game chat as embeds instead')
        except discord.HTTPException as e:
            log.warning('webhook setup failed: %s', e)
        return self.webhook

    async def game_says(self, name, text):
        """A player's chat line, posted as that player (webhook) or as an embed when webhooks are not allowed."""
        text = text[:1900]
        w = await self.ensure_webhook()
        if w:
            try:
                await w.send(content=text, username=webhook_name(name), avatar_url=head_url(name),
                             allowed_mentions=discord.AllowedMentions.none())
                return
            except discord.NotFound:
                self.webhook = None
                self.webhook_checked = 0
            except discord.HTTPException as e:
                log.warning('webhook send failed: %s', e)
        embed = discord.Embed(description=text, colour=0x55AA55)
        embed.set_author(name=name, icon_url=head_url(name))
        await self.say_in_chat('', embed=embed)

    # ---- bridge events -----------------------------------------------------------------------------------
    esc = staticmethod(discord.utils.escape_markdown)

    async def handle_event(self, e):
        t = e.get('t')
        if t == 'chat':
            await self.game_says(e['name'], e['text'])
        elif t == 'join':
            await self.say_in_chat(f"➕ **{self.esc(e['name'])}** joined the game")
        elif t == 'leave':
            await self.say_in_chat(f"➖ **{self.esc(e['name'])}** left the game")
        elif t == 'death':
            await self.say_in_chat(f"💀 {self.esc(e['message'])}")
        elif t == 'advancement':
            await self.say_in_chat(f"🏆 {self.esc(e['message'])}")
        elif t == 'announce':
            await self.say_in_chat(f"\U0001F48E **{self.esc(e['message'])}**")
        elif t == 'filter':
            words = ', '.join(e.get('censored', []) + [f"BLOCK:{w}" for w in e.get('blocked', [])])
            await self.staff_log(f"🚫 Filter hit in {e['source']} chat by **{self.esc(e['name'])}**: "
                                 f"`{e['original'][:300]}` → `{e['text'][:300]}` ({words})")
        elif t in ('linked', 'unlinked'):
            if e.get('discord_id'):
                await self.sync_role(e['discord_id'], t == 'linked')
            await self.staff_log(f"🔗 {t}: **{self.esc(e['name'])}** ({e.get('discord_id') or 'game side'})")

    async def set_online(self, online, boot=None):
        was = self.state.get('online')
        self.online = online
        if online:
            if was is False or (boot and self.state.get('boot') not in (None, boot)):
                await self.say_in_chat('🟢 **Server online**')
            self.state.update(online=True, boot=boot or self.state.get('boot'))
        else:
            if was is not False and was is not None:
                await self.say_in_chat('🔴 **Server offline**')
                await self.staff_log('Server went offline (idle)')
            self.state['online'] = False
        self.save_state()
        await self.update_presence()

    async def update_presence(self):
        if self.online:
            text = f'Leaf SMP · {len(self.players)} online'
        else:
            text = 'Leaf SMP · offline'
        try:
            await self.change_presence(activity=discord.Game(text),
                                       status=discord.Status.online if self.online else discord.Status.idle)
        except Exception as e:  # presence is cosmetic
            log.debug('presence: %s', e)

    async def refresh_players(self):
        try:
            st, data = await self.bridge.call('GET', '/v1/status')
            if st == 200:
                self.players = data['players']
        except Exception:
            pass

    async def bridge_loop(self):
        """Long-polls the server's events; reconnects with backoff while it is down."""
        boot, cursor, backoff, fails = None, 0, 1, 0
        while True:
            try:
                params = {'after': cursor, 'wait': 20}
                if boot:
                    params['boot'] = boot
                st, data = await self.bridge.call('GET', '/v1/events', timeout=40, **params)
                if st == 401:
                    log.error('bridge rejected the secret (401); check bridge_secret_file')
                    raise RuntimeError('unauthorized')
                if st != 200:
                    raise RuntimeError(f'status {st}')
                if data.get('reset'):
                    boot, cursor = data['boot'], data['next']
                    await self.set_online(True, boot)
                    await self.refresh_players()
                    await self.update_presence()
                    asyncio.create_task(self.sync_all_roles())
                else:
                    for e in data['events']:
                        try:
                            await self.handle_event(e)
                        except Exception:
                            log.exception('event %s failed', e.get('id'))
                        if e.get('t') in ('join', 'leave'):
                            await self.refresh_players()
                            await self.update_presence()
                    cursor = data['next']
                    if not self.online:
                        await self.set_online(True, boot)
                backoff, fails = 1, 0
            except asyncio.CancelledError:
                raise
            except Exception as e:
                fails += 1
                if fails == 1:
                    log.warning('bridge unreachable: %r', e)
                # Two failures in a row mean the server is down, not a slow poll.
                if fails >= 2 and self.online is not False:
                    await self.set_online(False)
                    boot = None
                await asyncio.sleep(backoff)
                backoff = min(backoff * 2, 20)

    # ---- Discord to game ---------------------------------------------------------------------------------
    async def on_message(self, m):
        if m.channel.id != self.chat_id or m.webhook_id or m.type not in (
                discord.MessageType.default, discord.MessageType.reply):
            return
        content, author_id, name = m.content, m.author.id, m.author.display_name
        if m.author.bot:
            # Test hook: with `test_prefix` set, a bot message "<prefix>id|name|text" stands for a user's message.
            prefix = CFG.get('test_prefix')
            if not (prefix and m.author.id in CFG.get('test_bot_ids', []) and content.startswith(prefix)):
                return
            parts = content[len(prefix):].split('|', 3)
            if len(parts) < 3:
                return
            author_id, name, content = parts[0], parts[1], parts[2]
            if content.startswith('/'):
                words = content[1:].split()
                reply = await self.run_command(words[0] if words else '', author_id, words[1:])
                return await self.say_in_chat(f'`test` {reply}')
        if not self.content_intent and not content and not m.attachments:
            if not self.warned_content:
                self.warned_content = True
                log.error('Message Content Intent is not enabled: cannot read Discord messages')
            return
        text = game_text(content, bool(m.attachments))
        if not text:
            return
        try:
            st, r = await self.bridge.call('POST', '/v1/say', {
                'discord_id': str(author_id), 'name': name, 'text': text, 'deny_blocked': True})
        except Exception as e:
            log.warning('cannot deliver to game: %r', e)
            try:
                await m.add_reaction('⚠️')
            except discord.HTTPException:
                pass
            return
        if st != 200:
            log.warning('say failed %s %s', st, r)
            return
        if r.get('censored') or r.get('blocked'):
            words = ', '.join(r['censored'] + [f'BLOCK:{w}' for w in r['blocked']])
            await self.staff_log(f"🚫 Filter hit in Discord by <@{author_id}> (`{author_id}`): "
                                 f"`{content[:300]}` ({words}){' — deleted' if not r['delivered'] else ''}")
        if not r['delivered']:
            try:
                await m.delete()
            except discord.HTTPException as e:
                log.warning('cannot delete blocked message: %s', e)
            await self.say_in_chat(f'<@{author_id}> that word is not allowed here.', delete_after=8)

    # ---- slash commands ----------------------------------------------------------------------------------
    OFFLINE = 'The Minecraft server is offline right now. Try again later.'

    async def cmd_link(self, user_id, code):
        try:
            st, r = await self.bridge.call('POST', '/v1/link', {'code': code.strip(), 'discord_id': str(user_id)})
        except Exception:
            return self.OFFLINE
        if st == 200:
            await self.sync_role(user_id, True)
            return (f"Linked to Minecraft account **{discord.utils.escape_markdown(r['name'])}**. You now have the "
                    f"**Linked** role and can use `/mystats`, `/shards`, `/season` and `/challenges`. Log in to the "
                    f"server to receive a one-time reward.")
        return ('That code is invalid or expired. Run `/link` in Minecraft for a new one '
                '(codes last 10 minutes and work once).')

    async def cmd_unlink(self, user_id):
        try:
            st, r = await self.bridge.call('POST', '/v1/unlink', {'discord_id': str(user_id)})
        except Exception:
            return self.OFFLINE
        if st == 200:
            await self.sync_role(user_id, False)
            return f"Unlinked from **{discord.utils.escape_markdown(r['name'])}**."
        return 'Your Discord account is not linked.'

    # ---- Linked role -------------------------------------------------------------------------------------
    async def linked_role(self, create=True):
        guild = self.get_guild(self.guild_id)
        if not guild:
            return None, None
        name = CFG.get('linked_role_name', 'Linked')
        role = guild.get_role(self.state.get('linked_role_id', 0)) or discord.utils.get(guild.roles, name=name)
        if not role and create:
            role = await guild.create_role(name=name, colour=discord.Colour(0x55AA55), mentionable=False,
                                           reason='Leaf SMP: linked Minecraft account')
            log.info('created role %s', role.id)
        if role:
            self.state['linked_role_id'] = role.id
            self.save_state()
        return guild, role

    async def sync_role(self, discord_id, linked):
        """Gives or takes the Linked role; failures are logged once, never raised."""
        await self.wait_until_ready()
        try:
            guild, role = await self.linked_role(create=linked)
            if not guild or not role:
                return
            try:
                member = guild.get_member(int(discord_id)) or await guild.fetch_member(int(discord_id))
            except discord.NotFound:
                return
            if linked and role not in member.roles:
                await member.add_roles(role, reason='Leaf SMP link')
            elif not linked and role in member.roles:
                await member.remove_roles(role, reason='Leaf SMP unlink')
        except discord.Forbidden:
            if not self.role_warned:
                self.role_warned = True
                log.warning('cannot manage the Linked role (needs Manage Roles, bot role above Linked)')
                await self.staff_log('⚠️ Cannot manage the **Linked** role: give the bot Manage Roles and put its role above Linked.')
        except Exception:
            log.exception('role sync failed')

    async def sync_all_roles(self):
        await self.wait_until_ready()
        try:
            st, r = await self.bridge.call('GET', '/v1/links')
        except Exception:
            return
        if st == 200:
            for d in r.get('links', {}):
                await self.sync_role(d, True)

    # ---- linked-only stats -------------------------------------------------------------------------------
    NOT_LINKED = ('You need to link your Minecraft account first: run `/link` in game to get a code, then use '
                  '`/link <code>` here. Linked players get the **Linked** role, these stats commands and a '
                  'one-time reward in game.')

    async def my_data(self, user_id):
        """(data, error text) for the linked player of this Discord user."""
        try:
            st, r = await self.bridge.call('GET', '/v1/me', discord_id=str(user_id))
        except Exception:
            return None, self.OFFLINE
        if st == 404:
            return None, self.NOT_LINKED
        if st != 200:
            return None, 'Stats are not available yet. Try again in a minute.'
        return r, None

    async def cmd_stat(self, user_id, what):
        r, err = await self.my_data(user_id)
        if err:
            return err
        esc = discord.utils.escape_markdown
        name = esc(r['name'])
        if not r.get('known'):
            return f'**{name}** has no season data yet. Join the server first.'
        season = r.get('season')
        sline = f"{SEASON_EMOJI.get(season, '')} **{season.capitalize()}**" if season else 'none yet'
        if what == 'season':
            return f'**{name}**: season {sline}'
        if what == 'shards':
            return f"**{name}**: {r['shards']} banked shard(s)"
        ch = r.get('challenges', [])
        clines = [f"{'✅' if c['claimed'] else '•'} {c['id']}: {c['progress']:,}/{c['goal']:,}" for c in ch]
        if what == 'challenges':
            return f"**{name}** — week {r['week']} challenges\n" + ('\n'.join(clines) or 'None this week.')
        return (f"**{name}**{' (online)' if r.get('online') else ''}\nSeason: {sline}\nShards: {r['shards']}\n"
                f"Playtime: {r['playtime_min']} min\nChallenges (week {r['week']}):\n" + ('\n'.join(clines) or 'none'))

    async def cmd_status(self):
        try:
            st, r = await self.bridge.call('GET', '/v1/status')
        except Exception:
            return '🔴 **Leaf SMP is offline.**'
        h, mnt = divmod(int(r['uptime_s']) // 60, 60)
        return (f"🟢 **Leaf SMP is online** — {len(r['players'])}/{r['max_players']} players, "
                f"up {h}h {mnt}m.")

    async def cmd_players(self):
        try:
            st, r = await self.bridge.call('GET', '/v1/status')
        except Exception:
            return '🔴 **Leaf SMP is offline.**'
        if not r['players']:
            return 'Nobody is online.'
        lines = [f"• {discord.utils.escape_markdown(p['name'])}" + (f" (<@{p['discord_id']}>)" if p['discord_id'] else '')
                 for p in r['players']]
        return f"**{len(lines)}/{r['max_players']} online**\n" + '\n'.join(lines)

    async def run_command(self, name, user_id, args):
        if name == 'link':
            return await self.cmd_link(user_id, args[0] if args else '')
        if name == 'unlink':
            return await self.cmd_unlink(user_id)
        if name == 'status':
            return await self.cmd_status()
        if name == 'players':
            return await self.cmd_players()
        if name in ('mystats', 'shards', 'season', 'challenges'):
            return await self.cmd_stat(user_id, 'all' if name == 'mystats' else name)
        return 'unknown command'

    def register_commands(self):
        tree = self.tree
        none = discord.AllowedMentions.none()

        @tree.command(name='link', description='Link your Minecraft account: run /link in game first to get a code')
        @app_commands.describe(code='The 6-character code from /link in game')
        async def link(inter: discord.Interaction, code: str):
            await inter.response.defer(ephemeral=True)
            await inter.followup.send(await self.cmd_link(inter.user.id, code), allowed_mentions=none)

        @tree.command(name='unlink', description='Unlink your Minecraft account')
        async def unlink(inter: discord.Interaction):
            await inter.response.defer(ephemeral=True)
            await inter.followup.send(await self.cmd_unlink(inter.user.id), allowed_mentions=none)

        for cname, what, desc in (('mystats', 'all', 'Your Leaf SMP season, shards and challenge progress (linked players)'),
                                  ('shards', 'shards', 'Your banked Leaf shards (linked players)'),
                                  ('season', 'season', 'Your Leaf season (linked players)'),
                                  ('challenges', 'challenges', 'Your progress on this week\'s challenges (linked players)')):
            def make(what):
                async def handler(inter: discord.Interaction):
                    await inter.response.defer(ephemeral=True)
                    await inter.followup.send(await self.cmd_stat(inter.user.id, what), allowed_mentions=none)
                return handler
            tree.command(name=cname, description=desc)(make(what))

        @tree.command(name='status', description='Is the Leaf SMP server up?')
        async def status(inter: discord.Interaction):
            await inter.response.defer(ephemeral=True)
            await inter.followup.send(await self.cmd_status(), allowed_mentions=none)

        @tree.command(name='players', description='Who is online on Leaf SMP?')
        async def players(inter: discord.Interaction):
            await inter.response.defer(ephemeral=True)
            await inter.followup.send(await self.cmd_players(), allowed_mentions=none)

    # ---- lifecycle ---------------------------------------------------------------------------------------
    async def setup_hook(self):
        await self.bridge.open()
        try:
            self.panel = StartPanel(self, Ec2(CFG))
            self.add_view(StartView(self.panel))
        except Exception as e:
            log.error('start button disabled: %s: %s', type(e).__name__, e)
        guild = discord.Object(id=self.guild_id)
        self.tree.copy_global_to(guild=guild)
        await self.tree.sync(guild=guild)
        self.loop_task = asyncio.create_task(self.bridge_loop())

    async def on_ready(self):
        log.info('logged in as %s; bridge channel %s; message content intent: %s',
                 self.user, self.chat_id, self.content_intent)
        if self.panel and not self.panel_tasks:
            try:
                await self.panel.setup()
                self.panel_tasks.append(asyncio.create_task(self.panel.refresh_loop()))
            except Exception as e:
                log.exception('start panel setup failed')
                await self.staff_log(f'⚠️ Start button setup failed: {type(e).__name__}: {e}')
        if self.seasons is None:
            self.seasons = SeasonsFeed(self)
            try:
                if await self.seasons.setup():
                    self.panel_tasks.append(asyncio.create_task(self.seasons.loop()))
            except Exception as e:
                log.exception('seasons feed setup failed')
                await self.staff_log(f'⚠️ Seasons feed setup failed: {type(e).__name__}: {e}')
        if not self.content_intent:
            await self.staff_log('⚠️ **Message Content Intent is disabled** in the Developer Portal: Discord → game '
                                 'chat cannot read messages. Enable it under Bot → Privileged Gateway Intents.')

    async def close(self):
        for t in self.panel_tasks:
            t.cancel()
        if self.loop_task:
            self.loop_task.cancel()
        await self.bridge.close()
        await super().close()


async def amain():
    token = read_secret(CFG['token_file'])
    for content in (True, False):
        intents = discord.Intents.default()
        if content:
            intents.message_content = True
            intents.members = True
        client = LeafBot(intents, content)
        try:
            await client.start(token)
            return
        except discord.PrivilegedIntentsRequired:
            log.error('Privileged intents (Message Content / Server Members) are not enabled in the Developer Portal; '
                      'starting without them')
            await client.close()
    raise SystemExit('cannot start')


def main():
    setup_logging()
    log.info('starting; config %s', CONFIG_PATH)
    delay = 5
    while True:
        t0 = time.time()
        try:
            asyncio.run(amain())
            return
        except SystemExit:
            raise
        except KeyboardInterrupt:
            return
        except Exception:
            log.exception('bot crashed')
        # A crash after a long run restarts quickly; a crash loop backs off.
        delay = 5 if time.time() - t0 > 300 else min(delay * 2, 120)
        time.sleep(delay)


if __name__ == '__main__':
    main()
