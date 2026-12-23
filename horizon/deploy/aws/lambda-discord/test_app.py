import base64
import json
import os
import time
import sys
import types
import unittest
from unittest.mock import Mock, patch

from nacl.signing import SigningKey
import app
import register


class BotTests(unittest.TestCase):
    def setUp(self):
        self.key = SigningKey.generate()  # ephemeral test key, never production
        self.public = self.key.verify_key.encode().hex()
        self.body = b'{"type":1}'
        self.stamp = str(int(time.time()))
        self.headers = {'X-Signature-Timestamp': self.stamp,
                        'X-Signature-Ed25519': self.key.sign(self.stamp.encode() + self.body).signature.hex()}

    def test_signature(self):
        self.assertTrue(app.verify(self.headers, self.body, self.public))
        self.assertFalse(app.verify(self.headers, self.body + b' ', self.public))
        self.assertFalse(app.verify(self.headers, self.body, SigningKey.generate().verify_key.encode().hex()))
        self.assertFalse(app.verify(self.headers, self.body, self.public, int(self.stamp) + 301))
        self.assertFalse(app.verify({}, self.body, self.public))
        self.headers['X-Signature-Ed25519'] = 'not hex'
        self.assertFalse(app.verify(self.headers, self.body, self.public))

    def test_handler_ping_and_rejection(self):
        event = {'requestContext': {'http': {'method': 'POST'}}, 'body': self.body.decode(), 'headers': self.headers}
        with patch.dict(os.environ, {'DISCORD_PUBLIC_KEY': self.public}):
            self.assertEqual(json.loads(app.handler(event, None)['body']), {'type': 1})
            event['body'] = base64.b64encode(self.body).decode()
            event['isBase64Encoded'] = True
            self.assertEqual(app.handler(event, None)['statusCode'], 200)
            event['headers'] = {}
            self.assertEqual(app.handler(event, None)['statusCode'], 401)
            event['body'] = '!'
            self.assertEqual(app.handler(event, None)['statusCode'], 400)

    def test_routing(self):
        ec2 = Mock()
        ec2.describe_instances.return_value = {'Reservations': [{'Instances': [
            {'State': {'Name': 'running'}, 'PublicIpAddress': '192.0.2.1'}]}]}
        payload = {'type': 2, 'guild_id': 'g', 'data': {'name': 'start'}, 'member': {'roles': []}}
        route = lambda: app.route(payload, ec2, 'i-test', 'g', 'admin')
        route()
        ec2.start_instances.assert_called_once_with(InstanceIds=['i-test'])
        payload['data']['name'] = 'status'
        self.assertIn('running', route()['data']['content'])
        ec2.describe_instances.assert_called_once_with(InstanceIds=['i-test'])
        payload['data']['name'] = 'stop'
        self.assertIn('admin role', route()['data']['content'])
        ec2.stop_instances.assert_not_called()
        payload['member']['roles'] = ['admin']
        route()
        ec2.stop_instances.assert_called_once_with(InstanceIds=['i-test'], Force=False)
        ec2.reset_mock()
        payload['guild_id'] = 'other'
        route()
        payload.pop('guild_id')
        route()
        payload['guild_id'] = 'g'
        payload['data']['name'] = 'unknown'
        route()
        self.assertEqual(ec2.mock_calls, [])

    def test_handler_ec2_error_is_ephemeral(self):
        body = json.dumps({'type': 2, 'guild_id': 'g', 'data': {'name': 'start'}}).encode()
        headers = {'x-signature-timestamp': self.stamp,
                   'x-signature-ed25519': self.key.sign(self.stamp.encode() + body).signature.hex()}
        event = {'requestContext': {'http': {'method': 'POST'}}, 'body': body.decode(), 'headers': headers}
        client = Mock()
        client.start_instances.side_effect = RuntimeError('private cloud error')
        boto = types.SimpleNamespace(client=Mock(return_value=client))
        config = types.SimpleNamespace(Config=Mock())
        with patch.dict(sys.modules, {'boto3': boto, 'botocore': types.ModuleType('botocore'), 'botocore.config': config}), \
             patch.dict(os.environ, {'DISCORD_PUBLIC_KEY': self.public, 'INSTANCE_ID': 'i-test',
                                     'DISCORD_GUILD_ID': 'g', 'DISCORD_ADMIN_ROLE_ID': 'admin'}):
            response = app.handler(event, None)
        self.assertEqual(response['statusCode'], 200)
        message = json.loads(response['body'])
        self.assertEqual(message['data']['flags'], 64)
        self.assertNotIn('private cloud error', response['body'])
        client.start_instances.assert_called_once_with(InstanceIds=['i-test'])

    def test_registration(self):
        values = register.commands()
        self.assertEqual([v['name'] for v in values], ['start', 'stop', 'status'])
        self.assertEqual(values[1]['default_member_permissions'], '0')


if __name__ == '__main__':
    unittest.main()
