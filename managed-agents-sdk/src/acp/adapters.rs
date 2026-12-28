use super::*;

mod codex;
mod dsh;
mod mcode;

static ADAPTERS: &[Adapter] = &[codex::ADAPTER, dsh::ADAPTER, mcode::ADAPTER];
pub(crate) const DEFAULT_ADAPTER: &str = codex::ADAPTER.id;

pub(crate) struct Adapter {
    pub id: &'static str,
    dir: &'static str,
    links: &'static str,
    writable_config: bool,
    pub config_required: bool,
    pub config_files: &'static [&'static str],
    trusted: &'static str,
    pub efforts: &'static [&'static str],
    steering: Steering,
    pub model_id: fn(Option<&str>, &str) -> String,
    pub update: fn(&Value, &mut Usage),
    command: &'static str,
}

pub(crate) fn adapter(id: &str) -> Option<&'static Adapter> {
    ADAPTERS.iter().find(|a| a.id == id)
}

#[derive(Clone, Copy)]
enum Steering {
    None,
    Advertised,
    Text(&'static str),
}

impl Adapter {
    pub fn steering_route(&self, init: &Value) -> Option<&'static str> {
        match self.steering {
            Steering::None => None,
            Steering::Text(method) => Some(method),
            Steering::Advertised
                if init["_meta"]["steering"]["supported"] == true
                    || init["agentCapabilities"]["_meta"]["steering"]["supported"] == true =>
            {
                Some("_session/steering")
            }
            _ => None,
        }
    }
}

/// A declaration describes the SDK path. Negotiated capabilities depend on the live harness.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    Unsupported,
    Negotiated,
    Supported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub resume: Support,
    pub steering: Support,
    pub interrupt: Support,
    pub pause: Support,
    pub reasoning_effort: Support,
    pub mcp: Support,
    pub usage: Support,
}

pub fn capabilities(id: &str) -> Option<Capabilities> {
    let a = adapter(id)?;
    Some(Capabilities {
        resume: Support::Negotiated,
        steering: match a.steering {
            Steering::None => Support::Unsupported,
            Steering::Advertised => Support::Negotiated,
            Steering::Text(_) => Support::Supported,
        },
        interrupt: Support::Supported,
        pause: if cfg!(target_os = "linux") {
            Support::Supported
        } else {
            Support::Unsupported
        },
        reasoning_effort: if a.efforts.is_empty() {
            Support::Unsupported
        } else {
            Support::Negotiated
        },
        mcp: Support::Negotiated,
        usage: Support::Negotiated,
    })
}

pub fn reasoning_efforts(id: &str) -> &'static [&'static str] {
    adapter(id).map_or(&[], |a| a.efforts)
}
pub fn adapters() -> impl Iterator<Item = &'static str> {
    ADAPTERS.iter().map(|a| a.id)
}

impl Cli<'_> {
    pub(super) fn command(&self) -> Result<String> {
        let a = adapter(self.adapter).ok_or("unsupported ACP server")?;
        let (dir, files, binary) = (a.dir, a.links, a.command);
        let policy = if self.permission == PermissionPolicy::TrustedSandbox {
            a.trusted
        } else {
            ""
        };
        let vars = exports(&self.credentials)?;
        Ok(format!(
            r#"set -e; umask 077;
{policy}
if test -d /skills; then
 mkdir -p "$HOME/.agents"
 if ! test -e "$HOME/.agents/skills" && ! test -L "$HOME/.agents/skills"; then ln -s /skills "$HOME/.agents/skills"; fi
fi
d="$HOME/{dir}"; mkdir -p "$d"
for f in {files}; do if test -f "/harness-config/$f"; then ln -sfn "/harness-config/$f" "$d/$f"; fi; done
{vars}{binary}"#
        ))
    }
}

/// Create the bundled adapter's configuration mount. The application authorizes the source.
pub fn config_mount(id: &str, source: impl Into<String>) -> Option<Mount> {
    let a = adapter(id)?;
    Some(Mount {
        source: source.into(),
        target: "/harness-config".into(),
        readonly: !a.writable_config,
    })
}
