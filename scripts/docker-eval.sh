#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
umask 077
image=${EVAL_IMAGE:-agent-eval:local}
case ${1:-} in
  build)
    context=$(mktemp -d)
    trap 'rm -rf -- "$context"' EXIT
    cp deploy/Eval.Dockerfile "$context/Dockerfile"
    install -m 755 "${EVAL_BIN:-target/debug/agent-eval}" "$context/agent-eval"
    docker build --network none -t "$image" "$context"
    exit
    ;;
  start) ;;
  *) echo "Usage: $0 build|start" >&2; exit 2 ;;
esac

: "${EVAL_STATE_DIR:?}" "${ADX_SERVER_ADDRESS:?}" "${ADX_TOKEN:?}"
[[ "$EVAL_STATE_DIR" = /* && "$EVAL_STATE_DIR" != / && "$(realpath -m "$EVAL_STATE_DIR")" = "$EVAL_STATE_DIR" ]]
mkdir -p "$EVAL_STATE_DIR"
opts=(--mount "type=bind,src=$EVAL_STATE_DIR,dst=$EVAL_STATE_DIR"
    -e EVAL_STATE_DIR -e EVAL_PORT -e EVAL_TAILSCALE_IP -e EVAL_TAILSCALE_DNS
    -e ADX_SERVER_ADDRESS -e ADX_TLS -e ADX_TOKEN -e MANAGED_AGENTS_PROXY)
count=0
declare -A mounted
for id in CODEX DSH MCODE; do
    tag=EVAL_${id}_IMAGE
    conf=EVAL_${id}_CONFIG
    [[ -n "${!tag:-}" ]] || continue
    path=${!conf:?Missing native config path}
    [[ "$path" = /* && "$path" != / && -d "$path" && "$(realpath "$path")" = "$path" ]]
    [[ "$path/" != "$EVAL_STATE_DIR/"* && "$EVAL_STATE_DIR/" != "$path/"* ]]
    if [[ -z "${mounted[$path]:-}" ]]; then
        opts+=(--mount "type=bind,src=$path,dst=$path,readonly")
        mounted[$path]=1
    fi
    opts+=(-e "$tag" -e "$conf")
    count=$((count+1))
done
((count)) || { echo "Set EVAL_<ADAPTER>_IMAGE and EVAL_<ADAPTER>_CONFIG" >&2; exit 1; }
exec docker run -d --name agent-eval --restart unless-stopped \
    --network host --init --user "$(id -u):$(id -g)" --read-only \
    --tmpfs /tmp:rw,nosuid,nodev,size=64m --cap-drop ALL \
    --security-opt no-new-privileges "${opts[@]}" "$image"
