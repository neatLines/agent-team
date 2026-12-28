FROM rust:1.95.0-bookworm AS git
RUN set -eu; mkdir -p /git-https/usr/lib/git-core; \
    cp /usr/lib/git-core/git-remote-http /git-https/usr/lib/git-core/; \
    ln -s git-remote-http /git-https/usr/lib/git-core/git-remote-https; \
    cp --parents /etc/ssl/certs/ca-certificates.crt /git-https; \
    ldd /usr/lib/git-core/git-remote-http | awk '$3 ~ /^\// {print $3}' | xargs cp -L -t /git-https/usr/lib/
FROM node:24-bookworm-slim AS common
COPY --from=git /git-https/ /
COPY --from=git /usr/bin/git /usr/bin/git
COPY --from=git /usr/share/git-core/templates /usr/share/git-core/templates
WORKDIR /app
USER 1000:1000

FROM common AS pi
COPY node_modules ./node_modules
