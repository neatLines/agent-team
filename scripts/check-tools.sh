#!/bin/sh
set -eu
for tool in node npm git curl wget ssh scp rsync jq rg tar unzip zip python3 pdftotext make kubectl helm cargo rustc gcc g++ protoc pkg-config; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
git --version
cargo --version
rustc --version
cargo fmt --version
cargo clippy --version
protoc --version
python3 -c 'import docx, openpyxl, ssl, yaml; print(yaml.safe_load("tools: ready")["tools"])'
kubectl version --client
helm version --short
