#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
umask 077
image=${TEAM_IMAGE:-agent-team-web:local}
case ${1:-} in
  build)
    context=$(mktemp -d)
    trap 'rm -rf -- "$context"' EXIT
    cp deploy/Team.Dockerfile "$context/Dockerfile"
    cp "${TEAM_BIN:-target/debug/team}" "$context/team"
    docker build --network none -t "$image" "$context"
    exit
    ;;
  deploy) ;;
  *) echo "Usage: $0 build|deploy" >&2; exit 2 ;;
esac

config="$HOME/.config/agent-team"
set -a
source "${ADX_ENV_FILE:-$config/adx.env}"
set +a
: "${ADX_SERVER_ADDRESS:?}" "${ADX_TOKEN:?}"

endpoint=$(tailscale status --json | node -e '
const status=JSON.parse(require("fs").readFileSync(0))
const ip=status.Self.TailscaleIPs.find(ip=>require("net").isIPv4(ip))
if(status.BackendState!=="Running"||!ip) throw Error("Tailscale IPv4 unavailable")
console.log(ip,status.Self.DNSName||"")')
read -r TEAM_TAILSCALE_IP TEAM_TAILSCALE_DNS <<< "$endpoint"
export TEAM_TAILSCALE_IP TEAM_TAILSCALE_DNS TEAM_WEB_PORT=${TEAM_WEB_PORT:-8787}

source scripts/team-paths.sh
container=agent-team-web
docker image inspect "$image" >/dev/null
[[ $(id -u):$(id -g) == 1000:1000 ]]
for path in "$state" "$TEAM_MOUNT_ROOT" "$TEAM_RESOURCE_ROOTS"; do
  [[ ! -L $path && $(realpath -m "$path") == "$path" ]] || { echo "Unexpected link at $path" >&2; exit 1; }
  mkdir -p "$path"
done
exec 9>"$TEAM_HOME/team/deploy.lock"
flock -n 9
if docker container inspect "$container" >/dev/null 2>&1; then
  docker stop "$container"
  docker rm "$container"
fi
# A deployment starts a fresh development instance. Stop its ADX sessions
# before removing their bindings. Never traverse the external resource root.
(
  app=$PWD
  cd "$state"
  [[ ! -L .agent-env ]]
  [[ -d .agent-env ]] || exit 0
  TEAM_STATE_DIR="$state" "$app/target/debug/team" --release-environments
)
for path in "$state" "$TEAM_MOUNT_ROOT"; do
  find "$path" -xdev -mindepth 1 -delete
done
mkdir "$state/.agent-env"
mounts=(--mount "type=bind,src=$state,dst=/state"
        --mount "type=bind,src=$TEAM_MOUNT_ROOT,dst=$TEAM_MOUNT_ROOT"
        --mount "type=bind,src=$TEAM_RESOURCE_ROOTS,dst=$TEAM_RESOURCE_ROOTS,readonly")
exec docker run -d --name "$container" --restart unless-stopped \
  --network host --init --user 1000:1000 --cap-drop ALL --security-opt no-new-privileges \
  --read-only --tmpfs /tmp:rw,nosuid,nodev,size=128m "${mounts[@]}" \
  -e TEAM_TAILSCALE_IP -e TEAM_TAILSCALE_DNS -e TEAM_WEB_PORT -e TEAM_MCP_ADDR \
  -e TEAM_MOUNT_ROOT -e TEAM_RESOURCE_ROOTS \
  -e TEAM_DSH_CONFIG -e TEAM_CODEX_CONFIG -e TEAM_MCODE_CONFIG \
  -e ADX_SERVER_ADDRESS -e ADX_TLS -e ADX_TOKEN \
  -e MANAGED_AGENTS_PROXY -e TEAM_DSH_IMAGE -e TEAM_CODEX_IMAGE -e TEAM_MCODE_IMAGE \
  -e TEAM_CPU_MILLIS -e TEAM_MEMORY_MIB -e TEAM_CPU_LIMIT_MILLIS -e TEAM_MEMORY_LIMIT_MIB -e TEAM_IDLE_SECONDS -e TEAM_PAUSE_TTL_SECONDS -e TEAM_RUN_TIMEOUT_SECONDS \
  -e NO_PROXY=127.0.0.1,localhost -e no_proxy=127.0.0.1,localhost "$image"
