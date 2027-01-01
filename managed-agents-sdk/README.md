# Managed Agents SDK

将原生 Coding Agent 嵌入 Rust 应用。SDK 管理可恢复的会话，通过 ADX Core 申请环境，由 Execd 启动 Codex、DSH 或 MiniMax Code。模型请求由沙箱中的原生 CLI 直接发送。使用 SDK 无需启动 Team、Web 服务或模型转发进程。

[SDK 设计文档](DESIGN.md)从一个跨沙箱的检视任务出发，解释状态归属、消息时序、原生检查点和故障恢复的边界。

## 会话设计

应用希望在重启后继续向同一个智能体发消息。此时，上一次的 CLI 进程已经退出，ADX 环境可能暂停或过期，应用仍然持有原来的业务会话键。SDK 将这些生命周期分开，调用方只需选定会话并提交下一条消息。

| 对象 | 需要保留什么 | 何时变化 |
| --- | --- | --- |
| Agent 与 Profile | 可复用的身份、执行器和模型选择 | 应用调整执行配置时 |
| SDK Session | 业务键、Profile 快照、工作区配置、输入回执和可回查事件 | 提交、控制、恢复及结束时记录 |
| 原生会话 | CLI 的原生 ID、独立 HOME、确认标记 | 首次执行和显式重置时建立，续接依赖原生执行器 |
| ADX 环境 | 环境绑定、镜像和挂载 | 可空闲暂停，失效或挂载变化时重新申请 |
| CLI 进程 | 当前消息的执行状态 | 每条主消息启动一次，回复后退出 |

**SDK 维护应用能观察到的事件，CLI 维护模型上下文。** 模型压缩上下文不影响对已记录事件的查询。SDK 无法依靠展示文本重建 CLI 私有历史，也不自动重发结果未知的操作。服务进程退出后，需要应用重新打开会话库。

### MCP 配置

应用可在 `SessionConfig.mcp_servers` 传入 `Vec<McpServer>`，每项包含名称、HTTP URL 和请求头。SDK 将它们转换为 ACP 的 HTTP 服务声明，在新建、恢复或加载会话时传给原生执行器。配置会随会话保存，建议使用短期授权。启用出站代理时，MCP URL 中的私网 IPv4 地址加入执行器的 NO_PROXY。具体工具和消息调度由应用提供。

### 恢复时如何判断能否续接

1. 调用方用稳定业务键取得 Session。创建时保存 Agent 的 Profile。修改 Agent 默认值只影响新会话。已有会话通过 `session.refresh_profile().await` 在空闲时采用最新设置。停用检查始终使用 Agent 当前状态。
2. SDK 将原生目录挂载到 `/agent-state`。每个 Session 的当前上下文独享 `/agent-state/home`。在发送 prompt 前，SDK 将原生 ID 和未确认状态写入数据库。收到可信终态后，更新宿主机标记与数据库检查点。这包括 DSH 明确确认本轮因模型连接中断而结束的情况。
3. 下一条消息校验执行器、目录与标记，按协议能力调用 `session/resume` 或 `session/load`。确认原生身份后记录 `context_resumed`。回放的 ACP 历史不重复入账。
4. 原生状态未经确认、文件缺失或需要更换执行器时，返回 `Error::RecoveryRequired`。先核对外部操作、恢复目录或重新尝试续接。决定放弃原上下文后可在空闲时调用 `session.reset_context()?`，必要时再刷新 Profile。下一条新消息会使用新的原生目录。旧事件、已经产生的文件和旧 HOME 保留。
5. `environment_ready` 事件的 `workspace` 字段区分首次挂载、同一挂载、挂载变化、临时目录复用或新建。它描述挂载配置，不证明文件内容未被改变。

会话库、环境绑定目录、原生状态根目录和应用工作区需分别保留。详见[原生状态](src/sessions/native.rs)和[环境复用条件](src/sessions/lease.rs)。

## 选择入口

| 场景 | API | 示例 |
| --- | --- | --- |
| 多轮对话、进程重启后续接、查询历史、控制执行 | 异步 `managed_agents_sdk::sessions::Client` | [两轮会话](examples/session.rs) |
| 持久任务、跨应用重启取回结果 | `Session::enqueue`、`RunWorker::serve` | [独立 Worker](examples/durable_run.rs) |
| 按题隔离工作区、多轮执行、沙箱验收和版本比较 | `Session::run`、`Session::environment`、`Session::events_after`、`Session::close` | [测评接入案例](../docs/eval-managed-agents.md) · [Agent Eval 工作台](../eval/README.md) · [执行流程](../eval/src/engine.rs) |
| 应用自行管理 ADX 环境、CLI 会话 ID 和输入 | 阻塞式 `managed_agents_sdk::Adx` | [ACP 客户端](src/acp.rs) |

常规应用从会话 API 开始。底层 `Adx` 使用阻塞 HTTP 客户端，在 Tokio 中应将其创建、调用与释放放进阻塞工作线程。

## 运行第一个会话

在 Linux 上准备 Rust 1.95、可访问的 ADX Core、ADX 可拉取的 Codex ACP 镜像和[原生配置目录](../docs/native.md)。目录应位于 ADX 允许挂载的宿主路径。下面命令在仓库根目录执行。

```bash
# 仅验证 SDK，不访问模型
cargo test --locked -p managed-agents-sdk --all-targets

# 真实推理使用已设置的 ADX_TOKEN、ACP_IMAGE、ACP_CONFIG_PATH 和可挂载的 SDK_STATE_ROOT
export ADX_SERVER_ADDRESS=127.0.0.1:18444
export ADX_TLS=0
: "${ADX_TOKEN:?}" "${ACP_IMAGE:?}" "${ACP_CONFIG_PATH:?}" "${SDK_STATE_ROOT:?}"
export SESSION_STATE_DIR="$(mktemp -d "$SDK_STATE_ROOT/session.XXXXXXXX")"
# 只检查配置和 ADX，跳过创建会话和模型调用
cargo run --locked -p managed-agents-sdk --example session -- --check

# 提交消息、订阅事件、读取结果并续聊
cargo run --locked -p managed-agents-sdk --example session
```

示例默认使用 Codex。可设置 `ACP_ADAPTER=dsh` 或 `mcode` 并把对应镜像填入 `ACP_IMAGE`。`ACP_CONFIG_PATH` 是原生配置的宿主机目录，`ACP_MODEL` 可选。回环 HTTP 才使用 `ADX_TLS=0`。

`SDK_STATE_ROOT` 和 `ACP_CONFIG_PATH` 必须在 ADX 允许的挂载范围内。示例显式选择 `TrustedSandbox`，仅用于可信的隔离测试环境。示例注册一个 Agent，创建新的 Session，发送两次消息，然后归档并尝试释放环境。预期先看到 `READY`，再看到 `maple-72`。模型可能改变回复格式。示例保留 SQLite 数据库供检查，每次启动都使用新的会话请求 ID。

### 在执行前检查配置

`sessions::adapters()` 枚举已编译进 SDK 的执行器。`capabilities(id)` 和 `reasoning_efforts(id)` 返回静态声明。`config_mount(id, source)` 根据执行器构造 `/harness-config` 挂载。宿主目录授权仍由应用决定。

| 需要判断的事情 | 使用的接口 |
| --- | --- |
| 以当前 Agent 默认值执行候选配置 | `client.plan(agent_id, &config)` 不联网，不创建 Session |
| 检查已有会话下一次执行的配置 | `session.plan()` 使用空闲会话的快照，不主动刷新 |
| 检查本地文件及 ADX 连接 | `client.doctor(agent_id, &config).await` 或 `session.doctor().await` |
| 查询本次进程实际声明的能力 | 在 `EventKind::Capabilities` 事件中读取 `resume`、`steering`、`http_mcp`、`reasoning_effort` |

`doctor` 在计划解析成功后检查挂载目录、配置文件、凭据文件和 ADX 能力接口。`Check.mount_index` 指向配置中的挂载序号。`passed()` 表示已执行的检查均通过。镜像拉取、模型鉴权、真实挂载权限标为 `Deferred`。文件检查使用调用 SDK 的宿主进程权限。检查不创建沙箱，也不会替应用发起推理。完整调用见 [session.rs](examples/session.rs)。

### 验证中断恢复

使用上面的环境变量可单独运行真实模型回归。测试使用 `TrustedSandbox`，要求执行器运行一次 `sleep 20`。收到工具事件后请求停止，检查 ACP 取消确认，释放测试环境，再验证新环境的原生续接与随机标记。成功时清理测试目录，失败时保留现场。默认测试跳过这一项。

```bash
cargo test --locked -p managed-agents-sdk --test native_recovery native_cancel_and_recreate -- --ignored --nocapture
```

另一个测试验证 DSH 在模型连接中断后能否原生续接。请为 `ACP_IMAGE` 和 `ACP_CONFIG_PATH` 选择 DSH 镜像及配置，`ACP_MODEL` 选用支持代理的真实模型。测试只为第二条消息设置不可达的回环代理。恢复原配置后，重复同一请求只返回已保存的错误，下一条新消息必须在新环境里答出第一条消息的随机记号。

```bash
cargo test --locked -p managed-agents-sdk --test native_recovery dsh_model_transport_recovery -- --ignored --nocapture
```

## 接入已有应用

仓库内的同级应用可在 Cargo.toml 声明本地依赖。其他项目按实际检出位置调整相对路径。

```toml
[dependencies]
managed-agents-sdk = { path = "../managed-agents-sdk" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

一个应用进程打开一次会话库，后续通过克隆 Client 共享。完整可运行代码见 [session.rs](examples/session.rs)。以下片段演示如何给已配置的 Client 和 SessionConfig 传入稳定的业务标识。

```rust
use managed_agents_sdk::sessions::{Agent, Client, Message, SessionConfig, SessionInput};

async fn ask(client: &Client, config: &SessionConfig) -> managed_agents_sdk::Result<String> {
    let agent = client.register(&Agent { id: "writer".into() }).await?;
    let session = client.session(&SessionInput {
        agent_id: agent.id,
        request_id: "project-42/writer".into(),
    }).await?;
    session.configure(config).await?;
    let event = session.send(&Message::new("question-1", "列出项目入口文件")).await?;
    Ok(event.output.answer)
}
```

| 对象 | 含义与使用约定 |
| --- | --- |
| `Agent` / `Profile` | 可复用身份与执行配置。用 `client.configure` 设置 adapter、model、reasoning_effort、instructions、disabled 和 timeout_seconds。默认执行器为 codex，空模型 ID 沿用原生配置。空 reasoning_effort 保留原生会话设置。显式档位可从 sessions::reasoning_efforts 查询，SDK 在模型选择后通过 ACP 设置并核对回执 |
| `SessionInput.request_id` | 会话库内唯一的业务键。同一 Agent 重用此键会取回同一会话，换成另一 Agent 会冲突 |
| `Session.id` | SDK 分配的持久化编号，可通过 `client.get_session(id)` 重新打开 |
| `SessionConfig` | 会话指令与工作区。由应用提供已授权的 `WorkspaceSpec { cwd, mounts }`。更新配置要求会话空闲 |
| `Message.request_id` | 同一会话内的一次输入标识。相同 ID 和相同正文、会话指令、挂载、MCP 名称及地址复用原请求。MCP 请求头轮换不影响匹配。已结束的成功请求返回保存的结果 |
| `Message.text` | 应用组织的本次输入。初次建立原生上下文或指令变化时，SDK 将 Profile 和 Session 指令作为前缀。业务提示、记忆和消息筛选交给应用 |
| `MessageResult` | 成功回复，包含原输入 ID、正文，以及 `output` 中的模型、答案、`usage`、`duration_ms` 和 `stop_reason`。缺失的用量为 `None` |
| `Activity` | 单条输入的最新状态、可见文本、工具及用量快照。用 `session.status(request_id)` 定点查询或 `client.activity(limit).await` 查询最近记录 |
| `Event` | 带游标的持久记录，包含会话、可选输入 ID、时间、类型和内容。见[事件定义](src/sessions/events.rs) |

### Run、文件交付与批量执行

`Session::run` 启动一次进程内执行，返回可克隆的 [Run](src/sessions/run.rs)。可以在受理之后再订阅，事件从持久日志补读，按本次请求过滤，终态后自动结束。保存 `run.receipt()` 和最后处理完的事件 ID 后，可以用 `client.get_run(&receipt)` 及 `run.events_after(Some(id))` 继续观察，无需重交输入。

```rust
let run = session.run(&Message::new("review-1", "把结论写入 report.md")).await?;
let mut events = run.events()?;
while let Some(item) = events.recv().await {
    let event = item?;
    println!("{} {:?}", event.id, event.kind);
}
let reply = run.result()?;
let artifacts = session.artifacts();
let files = artifacts.list().await?;
let report = artifacts.read_text("report.md").await?;
artifacts.download("report.md", "review-1.md").await?;
```

- `status()` 返回进度，`result()` 立即查询，尚未结束时返回 `Conflict`。`wait().await` 等待终态。调用方等待超时时，`wait_timeout(duration).await` 返回 `Ok(None)`，任务仍可继续。运行时限到达由 `Err(Error::TimedOut)` 表示。使用 `pause`、`resume`、`cancel` 控制对应的输入。取消和终态可能竞争，最终结果以持久记录为准。
- [Artifacts](src/sessions/artifact.rs) 读取 Linux 宿主与 ADX 共享的显式工作目录挂载。应用负责授权和保留挂载源目录，使用可信的独立目录，读取期间不要重新配置或启动写入。默认沙箱内临时目录不支持此接口。应在执行空闲、关闭会话之前取回文件。
- `list()` 和 `list_dir("out")` 列出该层的普通文件名。`read` 返回完整字节，`read_text` 校验 UTF-8，`read_limited(path, n)` 在超过 n 字节时拒绝，只有 `preview(path, n)` 主动截取前缀。`download` 读取完整内容后在调用方指定的可信目录新建文件，拒绝覆盖。完整读取需要相应内存。
- 相对路径按目录逐级打开，拒绝越界、链接和特殊文件。匹配已挂载的 `/run/secrets/` 凭据值时拒绝交付。应用仍需审查其他敏感内容。可参考 [Lab 收集研究成果](../lab/src/research.rs) 和 [Eval 预览提交](../eval/src/engine.rs)。

[Batch](src/sessions/batch.rs) 是进程内并发调度器。默认并发为 1，同一会话的消息按输入顺序串行。不同会话可并行，返回的每个结果与输入位置一一对应。单项失败不丢弃其他结果，是否继续使用这些结果由应用决定。

```rust
let results = client.batch([
    (first.clone(), Message::new("trial-1", "检查边界条件")),
    (second.clone(), Message::new("trial-2", "检查错误处理")),
]).concurrency(2).run().await?;
for result in results {
    match result {
        Ok(reply) => println!("{}", reply.output.answer),
        Err(error) => eprintln!("{error}"),
    }
}
```

需要整批取消时用 `batch.start()?` 取得句柄，调用 `handle.cancel()` 后仍可 `handle.wait().await` 收集结果。可将 `handle.cancellation()` 返回的取消句柄交给另一任务调用 `cancel()`。排队项会跳过，本批启动的执行会收到取消请求，复用的外部请求只停止等待。丢弃句柄不会自动取消。批次本身不落盘，需要跨进程运行的输入请逐个使用下述持久队列。

### 独立 Worker 与长任务恢复

应用和 [RunWorker](src/sessions/worker.rs) 可以分别启动。应用在文件会话库上调用 `session.enqueue(&message).await?` 即可获得同样的 Run 句柄。Worker 可以晚于提交启动。使用 `client.pending_runs()?` 枚举尚未结束的持久任务，或凭业务侧保存的回执取回指定结果。

```rust
// 应用进程
let run = session.enqueue(&Message::new("long-1", "完成长任务")).await?;
let receipt = run.receipt();

// 独立进程，由服务管理器托管
RunWorker::open(db_path, runtime)?.serve(4).await?;

// 重启后的应用进程
let run = client.get_run(&receipt)?;
let result = run.wait().await?;
```

每个库只允许一个应用持有者和一个独立 Worker。二者应使用同一 SDK 版本、同一本地数据库路径、相同的绝对挂载路径及运行配置。Worker 使用自己的 RuntimeConfig 和 ADX 环境变量，切勿用权限更高或绑定目录不同的配置接管。不要混用旧版进程。SQLite 存储消息与会话配置，仅授权可信进程访问。

| 事件 | 处理 |
|---|---|
| 应用重启 | 独立 Worker 继续执行，重新打开 Client 后可查进度、订阅和控制 |
| 尚未领取 | 保持 queued，支持暂停、继续、取消。领取时重新检查 Agent 是否已停用 |
| Worker 领取后异常退出 | 下次 Worker 打开时将未确认执行标成 unknown，原因为 worker_restarted。核对外部操作后再决定下一步，不自动重发 |
| Worker 尚未启动或离线 | 队列不会自行推进。用进程管理器监督 Worker，调用方可设置等待超时 |
| 使用普通 run、send、submit 的进程退出 | 沿用原有恢复规则，由下一个 Client 将遗留的在途执行标为 unknown |

`serve(n)` 在最多 n 个并发位置上轮询。也可用 `run_once().await?` 领取并处理至多一项，返回值表示是否领取，任务成败通过 Run 查询。执行时限从 Worker 开始执行时计算。应用的评分、文件收集、业务归档及会话关闭仍由应用负责。

[独立进程示例](examples/durable_run.rs) 使用前文的 ADX、ACP 和 SESSION_STATE_DIR 配置，单独保存到 durable.db。示例启用 TrustedSandbox，只使用可信工作区。真实运行会调用模型。先构建，再于两个终端分别运行 Worker 和应用。

```bash
cargo build --locked -p managed-agents-sdk --example durable_run
# 终端 A
target/debug/examples/durable_run worker 2
# 终端 B
id=$(target/debug/examples/durable_run submit '请检查工作目录并简述结果')
target/debug/examples/durable_run wait "$id"
```

`cancel "$id"` 可请求取消，随后用 wait 核对结果。仅测试跨进程通信时，构建后执行 `node --test managed-agents-sdk/tests/worker.mjs`，使用本地模拟 ADX 和 ACP，不访问模型。

### 会话级观察与兼容接口

```rust
use managed_agents_sdk::sessions::{EventKind, Message, Session};

async fn observe(s: &Session, cursor: Option<i64>) -> managed_agents_sdk::Result<()> {
    let mut feed = s.subscribe(cursor)?;
    let receipt = s.submit(&Message::new("check-1", "列出问题")).await?;
    if matches!(s.status(&receipt.request_id)?.status.as_str(),
        "done" | "failed" | "unknown" | "cancelled" | "timed_out") {
        return Ok(());
    }
    while let Some(item) = feed.recv().await {
        let event = item?;
        // 应用处理完事件后可持久化 event.id，作为下次订阅的游标。
        if event.request_id.as_deref() == Some(receipt.request_id.as_str())
            && matches!(event.kind, EventKind::Completed | EventKind::Cancelled
                | EventKind::Failed | EventKind::TimedOut | EventKind::Unknown)
        {
            break;
        }
    }
    Ok(())
}
```

`submit` 返回 SDK 已接收的回执，`prompt_sent` 表示已写入执行器输入流。查询进度使用 `status`，读取已保存的回复使用 `session.result(request_id)`。后者不重新提交输入，执行中返回 `Conflict`，找不到返回 `NotFound`。若游标已越过其终态，订阅不会重复发送。`events_after(Some(cursor)).await` 每页最多 100 条。`subscribe` 按相同游标补读后继续跟随，关闭会话后结束。实时片段通过 `send_stream` 查看。工具事件通过 `call_id` 关联同一次调用。`update` 区分初次通知与更新，`status` 仅在执行器上报时存在。

DSH 通过原生 `turn/end` 确认模型传输错误且 ACP 返回对应的 prompt 错误时，`send` 返回 `Error::ModelTransport`，状态为 `failed`，原因为 `model_transport`。网络恢复后可以在同一 Session 中使用新的 `request_id` 发送后续指令。SDK 不会重跑旧请求，已经执行的工具可能仍有外部影响。

静态配置错误可按 `Error::Configuration(ConfigIssue)` 区分。环境准备或释放失败使用 `Error::Environment`。可识别的非正常结束，如 `max_tokens`、`refusal`，使用 `Error::Stopped(StopReason)`。`Unknown` 仍表示没有可信的最终结果，不能据此重发有外部副作用的消息。

## 运行配置与恢复

调用 `Client::open_with_config(db_path, runtime)` 指定 [RuntimeConfig](src/sessions/mod.rs)。`Client::open` 使用空镜像表，适合查看本地记录。发送消息前需提供对应执行器的镜像。

| 字段 | 约定 |
| --- | --- |
| `capacity` | `Capacity::new(cpu_millis, memory_mib)` 指定每个环境的资源请求，两个值均须为正。可追加 `.with_limits(cpu_millis, memory_mib)` 设置不低于请求的执行上限（ADX 字段 `cpu_limit`、`mem_limit`）。SDK 默认 1000 毫核、1024 MiB，应用可覆盖。资源变化时下次执行重新申请环境 |
| `images` | 执行器 ID 到镜像地址的映射，支持 `codex`、`dsh`、`mcode` |
| `bindings` | 环境绑定目录，默认 `.agent-env`。每个会话库使用专属目录，重启后沿用 |
| `native_root` | SDK 管理的持久状态根，默认 `bindings/native`。应用和 ADX 必须通过相同绝对路径访问它。与业务工作区分开，挂载目标 `/agent-state` 保留给 SDK |
| `permission` | `Decline` 默认拒绝 ACP 许可请求。`AllowOnce` 仅允许单次许可。`TrustedSandbox` 还会为 Codex 和 DSH 开启完全访问模式。原生 CLI 自身已有权限仍会生效 |
| `idle_seconds` / `pause_ttl_seconds` | 创建 ADX 环境时使用的空闲阈值和暂停保留时间，默认 180 秒、86400 秒 |
| `timeout_seconds` | 应用可选的执行时限（正整数秒）。Profile 也可设置 1 至 86400 秒。仅设置一项时使用该值，两项都设置时取较短值，均为 `None` 时不限时 |
| `proxy` | 可选的沙箱 HTTP 代理地址，传给支持代理环境变量的程序 |

创建环境前，SDK 将创建请求身份和规格持久化至绑定目录。重启后按需核对未完成的创建和释放操作。受理过的用户输入不会随环境请求重放。见[创建响应丢失时的处理](DESIGN.md#创建请求的响应丢了怎么办)。

每次独立推理启动一次 CLI，运行中追加的指令复用当前进程。中断、暂停和恢复使用原消息的 `request_id`。过期操作返回冲突或找不到请求。执行持有者重启后，之前无法确认的在途输入标为 `unknown`。应用需要核对外部副作用。

低层接口 `Cli.timeout` 使用 `Option<u64>`。传入 `None` 时，SDK 省略 ADX `process.start` 的 `timeout` 字段。各次 HTTP 请求仍有独立的网络超时。

每个会话同一时间运行一个推理请求。`send_interactive` 可接收阶段性文字，并在执行器支持时向当前请求追加指令。同会话多条消息的排队可使用 Batch，聊天唤醒由应用处理。`pause(request_id)`、`resume(request_id)`、`interrupt(request_id)` 操作指定的在途输入，`close` 归档会话并尝试释放环境。更多接口见[运行控制与分页](../docs/jobs.md)。

## 职责边界

应用选择 Agent 身份、工作目录、资源权限、协作对象和记忆文件的可见范围。SDK 接收处理后的指令、消息和挂载列表。ADX 提供执行环境。原生 CLI 直接访问授权文件和模型服务。

挂载到 `/harness-config` 的认证文件和 `/run/secrets` 下的凭据可被沙箱进程读取。传给 `session.environment().exec` 的命令以沙箱身份运行，调用方负责授权，并与会话消息串行调度。

源码入口包括[会话 API](src/sessions/session.rs)、[检查点与执行](src/sessions/runtime.rs)、[环境绑定](src/sessions/lease.rs)、[ACP 适配](src/acp.rs)。应用侧的实际调用见 [Team](../team/src/board.rs)。
