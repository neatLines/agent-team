mod board;
use managed_agents_sdk::sessions::RuntimeConfig;
const ADAPTERS: [&str; 3] = ["codex", "dsh", "mcode"];
fn image(adapter: &str) -> Option<String> {
    std::env::var(format!("TEAM_{}_IMAGE", adapter.to_ascii_uppercase()))
        .ok()
        .filter(|v| !v.trim().is_empty())
}
fn runtime(state: &std::path::Path) -> Result<RuntimeConfig, Box<dyn std::error::Error>> {
    let mut config = RuntimeConfig {
        capacity: managed_agents_sdk::Capacity::new(
            std::env::var("TEAM_CPU_MILLIS")
                .unwrap_or_else(|_| "1000".into())
                .parse()?,
            std::env::var("TEAM_MEMORY_MIB")
                .unwrap_or_else(|_| "2048".into())
                .parse()?,
        )?
        .with_limits(
            std::env::var("TEAM_CPU_LIMIT_MILLIS")
                .unwrap_or_else(|_| "4000".into())
                .parse()?,
            std::env::var("TEAM_MEMORY_LIMIT_MIB")
                .unwrap_or_else(|_| "6144".into())
                .parse()?,
        )?,
        images: ADAPTERS
            .into_iter()
            .filter_map(|a| image(a).map(|v| (a.to_owned(), v)))
            .collect(),
        bindings: state.join(".agent-env"),
        native_root: Some(
            std::env::var_os("TEAM_MOUNT_ROOT")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| "/srv/agent-team/resources/managed".into())
                .join("native"),
        ),
        permission: managed_agents_sdk::PermissionPolicy::TrustedSandbox,
        proxy: std::env::var("MANAGED_AGENTS_PROXY").ok(),
        timeout_seconds: match std::env::var("TEAM_RUN_TIMEOUT_SECONDS") {
            Ok(v) if v.is_empty() => None,
            Ok(v) => Some(
                v.parse::<u64>()
                    .ok()
                    .filter(|n| (1..=86400).contains(n))
                    .ok_or("TEAM_RUN_TIMEOUT_SECONDS must be 1..=86400 or unset")?,
            ),
            Err(std::env::VarError::NotPresent) => None,
            Err(err) => return Err(err.into()),
        },
        ..Default::default()
    };
    if let Ok(v) = std::env::var("TEAM_IDLE_SECONDS") {
        config.idle_seconds = v.parse()?
    }
    if let Ok(v) = std::env::var("TEAM_PAUSE_TTL_SECONDS") {
        config.pause_ttl_seconds = v.parse()?
    }
    Ok(config)
}
fn state_dir() -> std::path::PathBuf {
    std::env::var_os("TEAM_STATE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| ".".into())
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().nth(1).as_deref() == Some("--release-environments") {
        tokio::task::spawn_blocking(|| {
            managed_agents_sdk::sessions::release_all(&state_dir().join(".agent-env"))
        })
        .await?
        .map_err(|e| e.to_string())?;
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--web") {
        return board::serve(std::env::args().nth(2).as_deref() == Some("--tailscale")).await;
    }
    Err("Use --web to start Team".into())
}
