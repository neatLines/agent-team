use super::*;

pub(super) const ADAPTER: Adapter = Adapter {
    id: "codex",
    dir: ".codex",
    links: "auth.json config.toml",
    writable_config: true,
    config_required: false,
    config_files: &["auth.json"],
    trusted: "export INITIAL_AGENT_MODE=agent-full-access",
    efforts: &[
        "low",
        "medium",
        "high",
        "xhigh",
        "max",
        "ultra",
        "persistent",
    ],
    steering: Steering::Advertised,
    model_id: |_, model| model.into(),
    update: |_, _| {},
    command: r#"CODEX_HOME="$HOME/.codex" CODEX_PATH=/usr/local/bin/codex exec /opt/codex-acp/node_modules/.bin/codex-acp"#,
};
