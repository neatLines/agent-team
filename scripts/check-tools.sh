#!/bin/sh
set -eu
for tool in node npm git curl wget ssh scp rsync jq rg tar unzip zip python3 make kubectl helm; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
git --version
python3 -c 'import ssl, yaml; print(yaml.safe_load("tools: ready")["tools"])'
kubectl version --client
helm version --short
