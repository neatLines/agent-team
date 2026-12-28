#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
ctx=$(mktemp -d)
trap 'rm -rf -- "$ctx"' EXIT
mkdir "$ctx/bin"
for tool in kubectl helm; do
    install -m 0755 "$(type -P "$tool")" "$ctx/bin/$tool"
done
install -m 0755 deploy/cargo.sh "$ctx/bin/cargo"
cp deploy/Common.Dockerfile "$ctx/Dockerfile"
docker build "$@" --target common -t agent-team-common:session "$ctx"
docker run --rm --network none -i agent-team-common:session sh <scripts/check-tools.sh
