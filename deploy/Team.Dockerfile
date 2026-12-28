# Build with scripts/docker-web.sh build using an isolated context.
FROM rust:1.95-bookworm
WORKDIR /app
COPY team /app/team
RUN chmod -R a+rX /app \
    && curl --version && git --version
ENV TEAM_STATE_DIR=/state HOME=/home/team
USER 1000:1000
ENTRYPOINT ["/app/team", "--web", "--tailscale"]
