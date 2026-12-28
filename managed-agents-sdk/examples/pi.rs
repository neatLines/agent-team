use managed_agents_sdk::*;
use serde_json::json;
fn main() -> Result<()> {
    let adx = Adx::from_env()?;
    let workspace = WorkspaceSpec {
        mounts: vec![Mount {
            source: std::env::var("PI_CONFIG_PATH")?,
            target: "/harness-config".into(),
            readonly: true,
        }],
        ..Default::default()
    };
    let e = adx.create(&std::env::var("TEAM_PI_IMAGE")?, &workspace, 60, 3600)?;
    let r = adx.send(
        &e,
        Cli {
            adapter: "pi",
            home: "/tmp/pi",
            session: None,
            model: "",
            cwd: "/tmp",
            envs: json!({}),
            credentials: vec![],
            timeout: 120,
        },
        "Reply only with PI_OK",
        || Control::Run,
        |_| {},
    );
    adx.release(&e)?;
    println!("{}", r?.answer);
    Ok(())
}
