use super::*;
impl Cli<'_> {
    pub(super) fn command(&self) -> Result<String> {
        let (dir, files, binary) = match self.adapter {
            "codex" => (
                ".codex",
                "auth.json config.toml",
                r#"CODEX_HOME="$HOME/.codex" CODEX_PATH=/usr/local/bin/codex exec /opt/codex-acp/node_modules/.bin/codex-acp"#,
            ),
            "mcode" => (
                ".minimax",
                "config.yaml",
                "exec /opt/mcode/node_modules/.bin/mcode acp --config /harness-config/config.yaml",
            ),
            "dsh" => (
                ".dsh",
                ".credentials.yaml",
                r#"
cat > "$HOME/acp-usage.mjs" <<'DSH_USAGE'
export const name = "acp-usage";
export function apply(ctx) {
 ctx.on("session/event", (session, event) => {
  if (event.type !== "assistant/message" || !event.data.usage) return;
  const {inputTokens, outputTokens, cacheReadTokens, cacheWriteTokens} = event.data.usage;
  const update = {sessionUpdate:"_dsh/usage", inputTokens, outputTokens, cacheReadTokens, cacheWriteTokens};
  process.stdout.write(JSON.stringify({jsonrpc:"2.0",method:"session/update",params:{sessionId:session.header.id,update}})+"\n");
 });
}
DSH_USAGE
node -e '
 const yaml=require("/opt/dsh/node_modules/yaml"),fs=require("node:fs");
 const patch=yaml.parse(fs.readFileSync("/harness-config/cordis.patch.yml","utf8"));
 const base=patch.findLast(p=>p.id==="agent-default-model")?.config;
 const overlay=[{insert:[{id:"acp-usage",name:"./acp-usage.mjs"}]}];
 if(patch.some(p=>p.insert?.some?.(x=>x.name==="@deepseek-ai/dsh-credentials-local"))) overlay.push({id:"credentials",disabled:true});
 if(base) overlay.push({id:"acp",config:{provider:base.provider,model:process.env.CLI_MODEL||base.model}});
 console.log(JSON.stringify(overlay));
' > "$HOME/acp.yml"
NARB_DISABLE_NATIVE_CACHE=1 exec /usr/local/bin/node /opt/dsh/lib/bin.js --profile acp --patch /harness-config/cordis.patch.yml --patch "$HOME/acp.yml""#,
            ),
            _ => return Err("unsupported ACP server".into()),
        };
        let policy = match (self.permission, self.adapter) {
            (PermissionPolicy::TrustedSandbox, "codex") => {
                "export INITIAL_AGENT_MODE=agent-full-access"
            }
            (PermissionPolicy::TrustedSandbox, "dsh") => {
                "export DSH_PERMISSION_MODE=danger-full-access"
            }
            _ => "",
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
