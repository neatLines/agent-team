#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")/.."
umask 077
set -a
. "${ADX_ENV_FILE:-$HOME/.config/agent-team/adx.env}"
set +a
export NO_PROXY="127.0.0.1,localhost${NO_PROXY:+,$NO_PROXY}"
export no_proxy="127.0.0.1,localhost${no_proxy:+,$no_proxy}"
source scripts/team-paths.sh
export PI_CONFIG_PATH=${PI_CONFIG_PATH:-$TEAM_HOME/resources/${TEAM_PI_CONFIG:?}}
exec ./target/debug/examples/pi
