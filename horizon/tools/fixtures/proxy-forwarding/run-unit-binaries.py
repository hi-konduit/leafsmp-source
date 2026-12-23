"""Rerun already-built relevant Rust test binaries, with explicit test counts."""
from pathlib import Path
import os, subprocess
for stem,marker in [('horizon_protocol','forwarding::tests::'),('horizon_server','reference::the_server_reference_is_up_to_date'),('horizon_server_files','properties::tests::forwarding_fails_closed_on_invalid_configuration')]:
    candidates=[p for p in Path('target/fast/deps').glob(stem+'-*') if p.is_file() and os.access(p,os.X_OK) and marker.encode() in p.read_bytes()]
    assert candidates, stem
    binary = max(candidates, key=lambda p: p.stat().st_mtime_ns)
    print('TEST BINARY', binary, flush=True)
    subprocess.run([str(binary.resolve())],check=True)
