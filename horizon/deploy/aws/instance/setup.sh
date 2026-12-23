#!/usr/bin/env bash
# Operator-only installation on a NEW Ubuntu 24.04 EC2 instance. Never run locally.
set -euo pipefail
[[ ${EUID} -eq 0 ]] || { echo 'Run as root on the new EC2 instance.' >&2; exit 1; }
[[ ${1:-} == --new-ec2-instance ]] || { echo 'Requires --new-ec2-instance.' >&2; exit 1; }
source_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
command -v java >/dev/null || { echo 'Install a tested Java 25 runtime first.' >&2; exit 1; }
[[ -f /srv/horizon/server.properties && -f /srv/horizon/eula.txt ]] || {
    echo 'Mount EBS and stage fresh world configuration and accepted EULA first.' >&2; exit 1;
}
for artifact in horizon-engine velocity.jar viaproxy.jar geyser.jar; do
    [[ -f /opt/horizon/${artifact} ]] || { echo "Missing /opt/horizon/${artifact}" >&2; exit 1; }
done
getent passwd horizon >/dev/null || useradd --system --home-dir /srv/horizon --shell /usr/sbin/nologin horizon
install -d -m 700 -o horizon -g horizon /srv/horizon/{home,resources,.horizon,velocity,viaproxy,geyser}
install -d -m 700 /etc/horizon
install -m 755 "${source_dir}/run-engine.py" "${source_dir}/idle-shutdown.py" /opt/horizon/
install -m 644 "${source_dir}/"*.service "${source_dir}/"*.timer /etc/systemd/system/
chown -R horizon:horizon /srv/horizon
systemctl daemon-reload
printf '%s\n' 'Installed only. Finish config and acceptance checks in PLAN.md before creating /etc/horizon/READY and enabling units.'
