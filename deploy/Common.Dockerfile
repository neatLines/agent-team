ARG RUST_IMAGE=rust:1.95.0-bookworm
FROM ${RUST_IMAGE} AS rust
RUN rustup component add rustfmt clippy
FROM node:24-bookworm-slim AS common
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    ca-certificates curl wget git openssh-client rsync jq ripgrep file less procps \
    tar gzip xz-utils unzip zip make python3 python3-venv python3-yaml python3-openpyxl python3-docx poppler-utils \
    && rm -rf /var/lib/apt/lists/*
COPY bin/kubectl bin/helm /usr/local/bin/
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    build-essential pkg-config libssl-dev protobuf-compiler cmake \
    && rm -rf /var/lib/apt/lists/*
COPY --from=rust /usr/local/rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/ /opt/rust/
COPY bin/cargo /usr/local/bin/cargo
RUN for tool in rustc rustdoc rustfmt cargo-fmt clippy-driver cargo-clippy; do ln -s "/opt/rust/bin/$tool" "/usr/local/bin/$tool"; done
WORKDIR /app
USER 1000:1000
RUN kubectl version --client && helm version --short
