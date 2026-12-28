ARG BASE=agent-team-common:session
FROM ${BASE} AS codex
COPY codex codex-code-mode-host rg /usr/local/bin/
FROM ${BASE} AS dsh
COPY dsh /opt/dsh
