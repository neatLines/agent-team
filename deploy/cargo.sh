#!/bin/sh
set -eu
# ADX starts commands through Execd. Keep build artifacts in the CLI's own HOME.
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/cargo-target}"
exec /opt/rust/bin/cargo "$@"
