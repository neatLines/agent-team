use super::*;

pub(super) const ADAPTER: Adapter = Adapter {
    id: "mcode",
    dir: ".minimax",
    links: "config.yaml",
    writable_config: false,
    config_required: true,
    config_files: &["config.yaml"],
    trusted: "",
    efforts: &[],
    steering: Steering::Text("mcode/session/steer"),
    model_id: |_, model| model.into(),
    update: |_, _| {},
    command: "exec /opt/mcode/node_modules/.bin/mcode acp --config /harness-config/config.yaml",
};
