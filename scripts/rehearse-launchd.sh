#!/bin/bash
# usage: scripts/rehearse-launchd.sh <tree with bin/ and src/service/main.ts> <TypeScript checkout>
set -euo pipefail
root=$(cd "$1" && pwd -P); ts=$(cd "$2" && pwd -P)
node=$(node -p process.execPath)
label="dev.fleet.rehearsal.$$"
home=$(mktemp -d /tmp/fr-XXXX); home=$(cd "$home" && pwd -P)
config="$home/config"; data="$home/data"
mkdir -p "$config" "$data" "$home/Library/LaunchAgents" "$home/state" "$home/.claude"
printf '#!/bin/sh\nexit 0\n' > "$home/herdr"; chmod 755 "$home/herdr"
printf 'timezone = "Europe/Paris"\n[binaries]\nnode = "%s"\nherdr = "%s"\n' "$node" "$home/herdr" > "$config/fleet.toml"
plist="$home/Library/LaunchAgents/$label.plist"
cleanup() { launchctl bootout "gui/$(id -u)/$label" 2>/dev/null || true; }
trap cleanup EXIT
cat > "$plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>$label</string>
<key>ProgramArguments</key><array><string>$node</string><string>$ts/src/daemon/main.ts</string></array>
<key>WorkingDirectory</key><string>$ts</string>
<key>EnvironmentVariables</key><dict><key>PATH</key><string>/usr/bin:/bin</string><key>FLEET_CONFIG_DIR</key><string>$config</string><key>FLEET_DATA_DIR</key><string>$data</string></dict>
<key>RunAtLoad</key><true/><key>KeepAlive</key><true/>
<key>StandardErrorPath</key><string>$home/ts.log</string>
</dict></plist>
PLIST
launchctl bootstrap "gui/$(id -u)" "$plist"
for _ in $(seq 100); do [ -S "$data/fleet.sock" ] && break; sleep 0.1; done
echo "== TS daemon under launchd"; launchctl print "gui/$(id -u)/$label" | grep -E "^\s*(pid|state) ="
echo "== old TS updater call: node $root/src/service/main.ts activate"
env -i HOME="$home" PATH="/usr/bin:/bin:$(dirname "$node")" USER="$USER" \
  FLEET_SERVICE_LABEL="$label" FLEET_CONFIG_DIR="$config" FLEET_DATA_DIR="$data" HERDR_PLUGIN_STATE_DIR="$home/state" \
  "$node" "$root/src/service/main.ts" activate
echo "== exit $?"
fail() { echo "REHEARSAL FAILED: $1" >&2; exit 1; }
program=$(plutil -extract ProgramArguments.0 raw -o - "$plist")
echo "== plist runs: $program"
case "$program" in
"$root/bin/fleet-daemon" | "$data"/app/*/bin/fleet-daemon) ;;
*) fail "the plist runs $program" ;;
esac
pid=$(launchctl print "gui/$(id -u)/$label" | sed -n 's/^[[:space:]]*pid = \([0-9]*\)$/\1/p' | head -1)
echo "== launchd pid: $pid"
backups=$(ls "$data" | grep -c '^fleet\.sqlite\.pre-rust-' || true)
echo "== backups: $backups"
[ "$backups" = 1 ] || fail "$backups pre-rust backups"
status=$(FLEET_SOCKET="$data/fleet.sock" "$root/bin/fleet" status)
echo "== status: $status" | head -3
served=$(printf '%s' "$status" | "$node" -e 'let s="";process.stdin.on("data",c=>s+=c).on("end",()=>console.log(JSON.parse(s).pid))')
[ -n "$pid" ] && [ "$served" = "$pid" ] || fail "status pid $served, launchd pid $pid"
echo "== user_version:"; sqlite3 "$data/fleet.sqlite.pre-rust-"* "pragma user_version; pragma integrity_check;"
echo "REHEARSAL PASSED (home $home)"
