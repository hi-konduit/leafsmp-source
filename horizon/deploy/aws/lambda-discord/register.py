#!/usr/bin/env python3
"""Operator-only registration. Reads bot token from environment; never prints it."""
import json
import os
import urllib.error
import urllib.request


def commands():
    return [{'name': name, 'description': description, 'type': 1,
             'default_member_permissions': '0' if name == 'stop' else None,
             'dm_permission': False}
            for name, description in [('start', 'Start the game instance'),
                                      ('stop', 'Stop the game instance (admin role only)'),
                                      ('status', 'Show instance state and public address')]]


def main():
    app = os.environ['DISCORD_APPLICATION_ID']
    guild = os.environ['DISCORD_GUILD_ID']
    if not app.isdigit() or not guild.isdigit():
        raise SystemExit('Application and guild IDs must be numeric.')
    request = urllib.request.Request(
        f'https://discord.com/api/v10/applications/{app}/guilds/{guild}/commands',
        data=json.dumps(commands()).encode(), method='PUT',
        headers={'Authorization': 'Bot ' + os.environ['DISCORD_BOT_TOKEN'],
                 'Content-Type': 'application/json', 'User-Agent': 'HorizonHosting/1.0'})
    try:
        with urllib.request.urlopen(request, timeout=15) as response:
            result = json.load(response)
        print(f'Registered {len(result)} guild commands.')
    except urllib.error.HTTPError as error:
        raise SystemExit(f'Registration failed: HTTP {error.code}') from None


if __name__ == '__main__':
    main()
