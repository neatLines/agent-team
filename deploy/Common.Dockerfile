FROM node:24-bookworm-slim AS common
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    ca-certificates curl wget git openssh-client rsync jq ripgrep file less procps \
    tar gzip xz-utils unzip zip make python3 python3-venv python3-yaml \
    && rm -rf /var/lib/apt/lists/*
COPY bin/kubectl bin/helm /usr/local/bin/
WORKDIR /app
USER 1000:1000
RUN kubectl version --client && helm version --short
