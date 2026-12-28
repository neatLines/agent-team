# Source after loading the deployment config. Docker deploy clears the state
# and managed subdirectories, so require a dedicated, canonical absolute root.
TEAM_HOME=${TEAM_HOME-/srv/agent-team}
if [[ $TEAM_HOME != /* || $TEAM_HOME == / || $(realpath -m -- "$TEAM_HOME") != "$TEAM_HOME" ]]; then
    echo 'TEAM_HOME must be a canonical absolute directory other than /' >&2
    return 1
fi
state="$TEAM_HOME/team/state"
export TEAM_MOUNT_ROOT="$TEAM_HOME/resources/managed"
export TEAM_RESOURCE_ROOTS="$TEAM_HOME/resources/external"
