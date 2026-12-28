FROM debian:bookworm-slim
COPY weed /usr/local/bin/weed
RUN mkdir /data && chown 1000:1000 /data
USER 1000:1000
ENTRYPOINT ["weed","mini","-dir=/data","-bucket=agent-team","-admin.ui=false","-s3.config=/config/s3.json"]
