"""Discord Function URL handler. No network access occurs at import time."""
import base64
import json
import os
import time

from nacl.exceptions import BadSignatureError
from nacl.signing import VerifyKey


def verify(headers, body, public_key, now=None):
    headers = {k.lower(): v for k, v in headers.items()}
    try:
        stamp = headers['x-signature-timestamp']
        if abs((time.time() if now is None else now) - int(stamp)) > 300:
            return False
        signature = bytes.fromhex(headers['x-signature-ed25519'])
        VerifyKey(bytes.fromhex(public_key)).verify(stamp.encode() + body, signature)
        return True
    except (KeyError, ValueError, TypeError, BadSignatureError):
        return False


def reply(message):
    return {'type': 4, 'data': {'content': message, 'flags': 64}}


def route(payload, ec2, instance, guild, admin_role):
    if payload.get('type') == 1:
        return {'type': 1}
    if payload.get('type') != 2 or payload.get('guild_id') != guild:
        return reply('Use this command in the configured server.')
    name = payload.get('data', {}).get('name')
    if name not in ('start', 'stop', 'status'):
        return reply('Unknown command.')
    if name == 'stop' and admin_role not in payload.get('member', {}).get('roles', []):
        return reply('The configured admin role is required.')
    if name == 'start':
        ec2.start_instances(InstanceIds=[instance])
        return reply('Start requested. Boot takes a few minutes; use /status. EC2 running does not mean game ready.')
    if name == 'stop':
        # Ordinary OS shutdown only. Never Force or SkipOsShutdown.
        ec2.stop_instances(InstanceIds=[instance], Force=False)
        return reply('Stop requested. The OS must finish the world save before shutdown.')
    data = ec2.describe_instances(InstanceIds=[instance])
    info = data['Reservations'][0]['Instances'][0]
    state = info['State']['Name']
    address = info.get('PublicIpAddress', 'no public address')
    return reply(f'EC2: {state}; {address}. Game readiness is not checked.')


def handler(event, context):
    try:
        if event.get('requestContext', {}).get('http', {}).get('method') != 'POST':
            return {'statusCode': 405, 'body': 'POST required'}
        raw = event.get('body', '')
        body = base64.b64decode(raw, validate=True) if event.get('isBase64Encoded') else raw.encode('utf-8')
        if not verify(event.get('headers', {}), body, os.environ['DISCORD_PUBLIC_KEY']):
            return {'statusCode': 401, 'body': 'invalid signature'}
        payload = json.loads(body)
        if not isinstance(payload, dict):
            raise ValueError('object required')
    except (ValueError, TypeError, UnicodeError):
        return {'statusCode': 400, 'body': 'invalid request'}
    try:
        # PING must work without touching EC2 or importing the AWS SDK.
        if payload.get('type') == 1:
            result = {'type': 1}
        else:
            import boto3
            from botocore.config import Config
            ec2 = boto3.client('ec2', region_name='us-west-1', config=Config(
                connect_timeout=0.4, read_timeout=1.2, retries={'total_max_attempts': 1}))
            result = route(payload, ec2, os.environ['INSTANCE_ID'],
                           os.environ['DISCORD_GUILD_ID'], os.environ['DISCORD_ADMIN_ROLE_ID'])
    except Exception:
        # Avoid credentials, tokens and raw cloud exceptions in responses/logs.
        result = reply('EC2 request failed. Check /status before retrying.')
    return {'statusCode': 200, 'headers': {'content-type': 'application/json'}, 'body': json.dumps(result)}
