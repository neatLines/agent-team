ARG BASE=agent-team-common:session
FROM ${BASE}
COPY node_modules /opt/mcode/node_modules
