import os, json, tempfile, pathlib, unittest
d = pathlib.Path(tempfile.mkdtemp())
(d / 'c.json').write_text(json.dumps({'bridge_url': 'http://x', 'bridge_secret_file': 's', 'token_file': 't', 'guild_id': '1', 'chat_channel_id': '2'}))
os.environ['LEAFBOT_CONFIG'] = str(d / 'c.json')
import bot


class T(unittest.TestCase):
    def test_mentions_stripped(self):
        self.assertEqual(bot.game_text('hi <@123> @everyone <@&5> there <#9>'), 'hi there')

    def test_emoji_and_attachment(self):
        self.assertEqual(bot.game_text('<:pog:123> nice', True), ':pog: nice [attachment]')
        self.assertEqual(bot.game_text('', True), '[attachment]')

    def test_length_limit(self):
        self.assertEqual(len(bot.game_text('a' * 1000)), bot.MAX_GAME_TEXT)

    def test_webhook_name(self):
        self.assertNotIn('discord', bot.webhook_name('MyDiscordFan').lower())
        self.assertLessEqual(len(bot.webhook_name('x' * 200)), 80)


if __name__ == '__main__':
    unittest.main()
