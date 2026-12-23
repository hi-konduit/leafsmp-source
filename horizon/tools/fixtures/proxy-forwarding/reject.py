#!/usr/bin/env python3
"""Actual protocol-777 login; reject missing, forged, mismatched plugin replies."""
from pathlib import Path
import hashlib, hmac, struct, sys
sys.path.insert(0,str(Path(__file__).resolve().parents[2]))
from vanilla_login import Connection, string, lab

def check(kind):
    c=Connection('127.0.0.1',35745)
    c.send(0,lab.varint(777)+string('localhost')+struct.pack('>H',35745)+lab.varint(2))
    c.send(0,string('BypassBot')+bytes(16))
    pid,data=c.receive()
    assert pid==4,(pid,data)
    pos,transaction=lab.parse_varint(data,0)
    pos,n=lab.parse_varint(data,pos)
    assert data[pos:pos+n]==b'velocity:player_info'
    assert data[pos+n:]==b'\x01'
    if kind=='missing':answer=lab.varint(transaction)+b'\0'
    else:
        body=b'\x01'+string('203.0.113.8')+bytes(16)+string('BypassBot')+b'\0'
        signature=hmac.new(b'bad-secret',body,hashlib.sha256).digest()
        answer=lab.varint(transaction+(kind=='transaction'))+b'\1'+signature+body
    c.send(2,answer)
    pid,data=c.receive()
    assert pid==0,(pid,data)
    text=data.decode(errors='replace')
    assert 'Invalid Velocity forwarding' in text,text
    if kind=='bad-secret':assert 'HMAC mismatch' in text,text
    print('PASS',kind,'rejected:',text)
    c.sock.close()
for kind in ['missing','bad-secret','transaction']:check(kind)
