#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")/.."
umask 077
export NO_PROXY="127.0.0.1,localhost${NO_PROXY:+,$NO_PROXY}"
export no_proxy="127.0.0.1,localhost${no_proxy:+,$no_proxy}"
config="$HOME/.config/agent-team"
set -a
source "${ADX_ENV_FILE:-$config/adx.env}"
set +a
source scripts/team-paths.sh
exec ./target/debug/team --web "$@"
