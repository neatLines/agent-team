# Build with scripts/docker-eval.sh build from a binary-only context.
FROM rust:1.95-bookworm
COPY agent-eval /usr/local/bin/agent-eval
USER 1000:1000
ENTRYPOINT ["/usr/local/bin/agent-eval"]
