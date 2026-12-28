#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
(
    unset TEAM_HOME
    source scripts/team-paths.sh
    [[ $TEAM_MOUNT_ROOT == /srv/agent-team/resources/managed ]]
)
(
    TEAM_HOME="/tmp/example team"
    source scripts/team-paths.sh
    [[ $TEAM_MOUNT_ROOT == "$TEAM_HOME/resources/managed" ]]
    [[ $TEAM_RESOURCE_ROOTS == "$TEAM_HOME/resources/external" ]]
    [[ $state == "$TEAM_HOME/team/state" ]]
)
for bad in / relative /tmp/../tmp; do
    if (TEAM_HOME=$bad; source scripts/team-paths.sh) 2>/dev/null; then
        echo "Unexpected deployment root: $bad" >&2
        exit 1
    fi
done
