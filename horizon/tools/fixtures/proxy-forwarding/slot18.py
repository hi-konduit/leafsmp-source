#!/usr/bin/env python3
"""Slot 18 only: copied test software/configs, fresh world, exact-PID shutdown."""
from pathlib import Path
import json, os, shutil, signal, socket, subprocess, sys, time
HOME = Path.home()
REPO = Path(__file__).resolve().parents[3]
S = HOME / 'pumpkin-e2e-18'
SOURCE = HOME / 'pumpkin-e2e-17/fresh'
JAVA = str(HOME / '.local/jdk25/bin/java')
NAMES = ['geyser', 'viaproxy', 'velocity', 'horizon']

def setup():
    assert not S.exists(), 'Refuse existing slot'
    for port in [35745,35746,35747,39313]:
        with socket.socket() as s: s.bind(('127.0.0.1',port))
    S.mkdir()
    (S/'.pumpkin-e2e').write_text('Horizon forwarding rehearsal slot 18')
    # Copy software/resources and configuration only; never slot 17 world/player state.
    shutil.copytree(SOURCE/'resources', S/'resources')
    for src,dest in [('proxy','velocity'),('viaproxy','proxy'),('geyser-test','geyser')]:
        shutil.copytree(SOURCE/src,S/dest,ignore=shutil.ignore_patterns('logs','cache','*.log','*.lck'))
    shutil.copy2(SOURCE/'geyser/Geyser-Standalone.jar',S/'geyser/Geyser-Standalone.jar')
    for name in ['eula.txt','server.toml','server.properties']:
        shutil.copy2(SOURCE/name,S/name)
    t=(S/'server.toml').read_text().replace(str(SOURCE),str(S)).replace('35735','35745')
    t=t.replace(str(S/'horizon-client'),str(REPO/'target/fast/horizon-client'))
    t=t.replace('"view_distance" = 10','"view_distance" = 4')
    t=t.replace('"online_mode" = false','"online_mode" = false\nforwarding_mode = "velocity"\nforwarding_secret_file = "velocity/forwarding.secret"')
    (S/'server.toml').write_text(t)
    t=(S/'server.properties').read_text().replace('35735','35745')
    (S/'server.properties').write_text(t)
    t=(S/'velocity/velocity.toml').read_text().replace('35736','35746').replace('35735','35745').replace('player-info-forwarding-mode = "none"','player-info-forwarding-mode = "modern"')
    (S/'velocity/velocity.toml').write_text(t)
    t=(S/'proxy/viaproxy.yml').read_text().replace('35737','35747').replace('35735','35746').replace('proxy-online-mode: true','proxy-online-mode: false').replace('target-version: Auto Detect (1.7+ servers)','target-version: "26.3"')
    (S/'proxy/viaproxy.yml').write_text(t)
    t=(S/'geyser/config.yml').read_text().replace('39302','39313').replace('39301','39314').replace('35736','35746')
    (S/'geyser/config.yml').write_text(t)
    for key in [S/'velocity/forwarding.secret',S/'velocity/plugins/floodgate/key.pem',S/'geyser/key.pem']:
        key.chmod(0o600)
    for name in ['home','launcher','xdg-data','xdg-config','logs','crash-reports']:(S/name).mkdir(exist_ok=True)
    shutil.copy2(SOURCE/'ops.json',S/'ops.json')
    ops=json.loads((S/'ops.json').read_text())
    ops.append(dict(uuid='cbb41d39-9a67-36f7-95fe-e8d24b6dbed7',name='HarnessBot',level=4,bypassesPlayerLimit=True))
    for name in ['FloodProof','FloodRenamed']:
        ops.append(dict(uuid='00000000-0000-0000-0004-62d53c8abac0',name='.'+name,level=4,bypassesPlayerLimit=True))
    (S/'ops.json').write_text(json.dumps(ops))
    (S/'whitelist.json').write_text('[]')
    print('Created isolated slot 18; backend 35745, Velocity 35746, ViaProxy 35747, Geyser UDP 39313')

def start(name):
    assert name in NAMES
    cwd=S if name=='horizon' else S/('proxy' if name=='viaproxy' else name)
    command = [str(REPO/'target/fast/horizon-server'),'run','--dir',str(S)] if name=='horizon' else [JAVA,'-Xms32m','-Xmx256m','-jar',{'velocity':'velocity.jar','viaproxy':'ViaProxy.jar','geyser':'Geyser-Standalone.jar'}[name]]
    if name=='viaproxy':command+=['config','viaproxy.yml']
    if name=='geyser':command+=['nogui']
    env={'HORIZON_HOME':S/'home','HORIZON_LAUNCHER_HOME':S/'launcher','XDG_DATA_HOME':S/'xdg-data','XDG_CONFIG_HOME':S/'xdg-config','HORIZON_LAUNCHER_NO_SELF_UPDATE':'1','HORIZON_NO_AUDIO':'1'}
    subprocess.run(['systemd-run','--user','--collect','--unit=hz18-'+name,'--working-directory='+str(cwd),*[f'--setenv={k}={v}' for k,v in env.items()],*command],check=True)
    time.sleep(.3)
    pid=subprocess.check_output(['systemctl','--user','show','hz18-'+name,'-p','MainPID','--value'],text=True).strip()
    if name in ['horizon','viaproxy']:(S/('server.pid' if name=='horizon' else 'proxy.pid')).write_text(pid)
    if name == 'horizon':
        deadline=time.monotonic()+45
        while time.monotonic()<deadline:
            result=subprocess.run([str(REPO/'target/fast/horizon-server'),'--dir',str(S),'status','--json'],capture_output=True,text=True)
            if result.returncode==0:
                status=json.loads(result.stdout)
                if status.get('phase')=='running' and (status.get('sample') or {}).get('game'):
                    break
            time.sleep(.25)
        else:raise RuntimeError('Slot 18 did not become ready')
    elif name == 'viaproxy':
        deadline=time.monotonic()+30
        while time.monotonic()<deadline:
            rows=Path('/proc/net/tcp').read_text()+Path('/proc/net/tcp6').read_text()
            if any(len(f:=l.split())>3 and f[1].endswith(':8BA3') and f[3]=='0A' for l in rows.splitlines()):break
            time.sleep(.25)
        else:raise RuntimeError('Slot 18 ViaProxy did not listen')
    print(name,pid)

def stop(name):
    assert name in NAMES
    p=subprocess.run(['systemctl','--user','show','hz18-'+name,'-p','MainPID','--value'],capture_output=True,text=True)
    pid=int(p.stdout.strip() or '0')
    if not pid:print(name,'inactive');return
    cwd=Path('/proc')/str(pid)/'cwd'
    expected=S if name=='horizon' else S/('proxy' if name=='viaproxy' else name)
    assert cwd.resolve()==expected,(pid,cwd.resolve())
    os.kill(pid,signal.SIGINT if name=='horizon' else signal.SIGTERM)
    for _ in range(240):
        if not Path('/proc',str(pid)).exists():break
        time.sleep(.25)
    else:raise RuntimeError(f'PID {pid} did not stop')
    print(name,'stopped PID',pid)

if sys.argv[1]=='setup':setup()
elif sys.argv[1]=='start':start(sys.argv[2])
elif sys.argv[1]=='stop':
    for n in (NAMES if len(sys.argv)==2 else [sys.argv[2]]):stop(n)
