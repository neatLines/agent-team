use super::*;

pub(super) const ADAPTER: Adapter = Adapter {
    id: "dsh",
    dir: ".dsh",
    links: ".credentials.yaml",
    writable_config: false,
    config_required: true,
    config_files: &["cordis.patch.yml", ".credentials.yaml"],
    trusted: "export DSH_PERMISSION_MODE=danger-full-access",
    efforts: &[],
    steering: Steering::None,
    model_id,
    update: usage,
    command: r#"
cat > "$HOME/acp-usage.mjs" <<'DSH_USAGE'
export const name = "acp-usage";
export function apply(ctx) {
 function notify(session, update) {
  process.stdout.write(JSON.stringify({jsonrpc:"2.0",method:"session/update",params:{sessionId:session.header.id,update}})+"\n");
 }
 ctx.on("session/event", (session, event) => {
  // A terminal transport error is distinct from a retry or a lost ACP stream.
  if (event.type === "turn/end" && event.data.reason?.kind === "error" && event.data.reason.error?.code === "TRANSPORT") {
   notify(session, {sessionUpdate:"_dsh/transport_error"});
   return;
  }
  if (event.type !== "assistant/message" || !event.data.usage) return;
  const {inputTokens, outputTokens, cacheReadTokens, cacheWriteTokens} = event.data.usage;
  notify(session, {sessionUpdate:"_dsh/usage", inputTokens, outputTokens, cacheReadTokens, cacheWriteTokens});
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
};

fn model_id(current: Option<&str>, model: &str) -> String {
    if let Some(id) = current
        && let Ok([provider, _]) = serde_json::from_str::<[String; 2]>(id)
    {
        return json!([provider, model]).to_string();
    }
    model.into()
}

// DSH reports uncached input separately. usage_update measures occupancy.
fn usage(u: &Value, usage: &mut Usage) {
    if u["sessionUpdate"] != "_dsh/usage" {
        return;
    }
    for field in ["inputTokens", "cacheReadTokens", "cacheWriteTokens"] {
        if let Some(v) = u[field].as_u64() {
            usage.input_tokens = Some(usage.input_tokens.unwrap_or_default().saturating_add(v));
        }
    }
    if let Some(v) = u["outputTokens"].as_u64() {
        usage.output_tokens = Some(usage.output_tokens.unwrap_or_default().saturating_add(v));
    }
}
