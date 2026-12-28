# Managed Agents SDK

将原生 Coding Agent 嵌入 Rust 应用。SDK 管理可恢复的会话，通过 ADX Core 申请环境，由 Execd 启动 Pi、Codex、DSH 或 MiniMax Code。模型请求由沙箱中的原生 CLI 直接发送。使用 SDK 无需启动 Team、Web 服务或模型转发进程。

## 会话设计

应用希望在重启后继续向同一个智能体发消息。此时，上一次的 CLI 进程已经退出，ADX 环境可能暂停或过期，应用仍然持有原来的业务会话键。SDK 将这些生命周期分开，调用方只需选定会话并提交下一条消息。

| 对象 | 需要保留什么 | 何时变化 |
| --- | --- | --- |
| Agent 与 Profile | 可复用的身份、执行器和模型选择 | 应用调整执行配置时 |
| SDK Session | 业务键、消息结果、工作区配置和成功检查点 | 每次成功回复后更新检查点 |
| 原生会话 | CLI 自己的历史文件和原生会话 ID | 由原生 CLI 维护，恢复依赖执行器和文件 |
| ADX 环境 | 环境绑定、镜像和挂载 | 可空闲暂停，失效或挂载变化时重新申请 |
| CLI 进程 | 当前消息的执行状态 | 每条消息启动一次，回复后退出 |

### 恢复时如何判断能否续接

以应用在两次成功回复之间重启为例。

1. 应用重新打开数据库，用相同的 Agent 和业务键取回 SDK Session。SDK 先核对消息请求 ID，已成功且输入一致的请求可以直接返回保存的结果。
2. 对于新消息，SDK 检查环境绑定。即使需要新建环境，也可以重新挂载原有的持久目录。
3. SDK 核对执行器和原生目录中的提交标记。匹配时才把上次保存的原生会话 ID 交给 CLI。执行器变更或标记缺失时，SDK 保留业务会话并建立新的原生上下文。
4. 只有执行成功才更新检查点。若服务在执行期间中断，尚未确认的操作可能已经写入文件或调用外部服务。SDK 将结果标记为 `unknown`，由应用核对后决定下一步。

**恢复会话和恢复进程是两件事。** SQLite 记录可以帮助应用找回已完成的回复，无法单独重建 CLI 的全部上下文，也不能让已终止的进程从中断点继续。执行器负责历史压缩与工具决策，应用负责长期记忆的筛选和授权。实现见[环境复用条件](src/sessions/lease.rs)和[检查点校验](src/sessions/runtime.rs)。

## 选择入口

| 场景 | API | 示例 |
| --- | --- | --- |
| 多轮对话、进程重启后续接、查询历史、控制执行 | 异步 `managed_agents_sdk::sessions::Client` | [两轮会话](examples/session.rs) |
| 应用自行管理 ADX 环境、CLI 会话 ID 和输入 | 阻塞式 `managed_agents_sdk::Adx` | [单次调用](examples/pi.rs) |

常规应用从会话 API 开始。底层 `Adx` 使用阻塞 HTTP 客户端，在 Tokio 中应将其创建、调用与释放放进阻塞工作线程。

## 运行第一个会话

在 Linux 上准备 Rust 1.95、可访问的 ADX Core、ADX 可拉取的 Pi 镜像和[原生配置目录](../docs/native.md)。目录应位于 ADX 允许挂载的宿主路径。下面命令在仓库根目录执行。

```bash
# 仅验证 SDK，不访问模型
cargo test --locked -p managed-agents-sdk --all-targets

# 运行真实推理。请先在当前终端设置 ADX_TOKEN、PI_IMAGE、PI_CONFIG_PATH
export ADX_SERVER_ADDRESS=127.0.0.1:18444
export ADX_TLS=0
export SESSION_STATE_DIR="$(mktemp -d)"
: "${ADX_TOKEN:?}" "${PI_IMAGE:?}" "${PI_CONFIG_PATH:?}"
cargo run --locked -p managed-agents-sdk --example session
```

`PI_IMAGE` 是镜像完整地址，`PI_CONFIG_PATH` 是宿主机绝对路径。回环 HTTP 才使用 `ADX_TLS=0`。如已加载 Team 的部署变量，可以用 `export PI_IMAGE="$TEAM_PI_IMAGE" PI_CONFIG_PATH="${TEAM_HOME:-/srv/agent-team}/resources/$TEAM_PI_CONFIG"` 映射示例需要的值。

示例注册一个 Agent，创建新的 Session，发送两次消息，然后归档并尝试释放环境。预期先看到 `READY`，再看到 `maple-72`。模型可能改变回复格式。示例保留 SQLite 数据库供检查，每次启动都使用新的会话请求 ID。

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
| `Agent` / `Profile` | 可复用身份与执行配置。用 `client.configure` 设置 adapter、model、instructions、disabled 和 timeout_seconds。默认执行器为 pi，空模型 ID 沿用原生配置 |
| `SessionInput.request_id` | 会话库内唯一的业务键。同一 Agent 重用此键会取回同一会话，换成另一 Agent 会冲突 |
| `Session.id` | SDK 分配的持久化编号，可通过 `client.get_session(id)` 重新打开 |
| `SessionConfig` | 会话指令与工作区。由应用提供已授权的 `WorkspaceSpec { cwd, mounts }`。更新配置要求会话空闲 |
| `Message.request_id` | 同一会话内的一次消息标识。新问题使用新 ID。已成功的相同请求可以重放，修改消息或上下文后重用 ID 会冲突 |
| `Message.memory` / `messages` | 调用方选取的参考资料和外部消息。SDK 按外部消息 ID 做有限去重，检查点最多保留最近 2048 个 ID |
| `Event` / `Activity` | 成功回复及执行快照。`send_stream` 返回活动快照通道，文本在 CLI 完成后返回，工具和用量取决于 CLI 上报 |

## 运行配置与恢复

调用 `Client::open_with_config(db_path, runtime)` 指定 [RuntimeConfig](src/sessions/mod.rs)。`Client::open` 使用空镜像表，适合查看本地记录。发送消息前需提供对应执行器的镜像。

| 字段 | 约定 |
| --- | --- |
| `capacity` | `Capacity::new(cpu_millis, memory_mib)` 指定每个环境的资源请求，两个值均须为正。SDK 默认 1000 毫核、1024 MiB，应用可覆盖。资源变化时下次执行重新申请环境 |
| `images` | 执行器 ID 到镜像地址的映射，支持 `pi`、`codex`、`dsh`、`mcode` |
| `bindings` | 环境绑定目录，默认 `.agent-env`。每个会话库使用专属目录，重启后沿用 |
| `idle_seconds` / `pause_ttl_seconds` | 创建 ADX 环境时使用的空闲阈值和暂停保留时间，默认 180 秒、86400 秒 |
| `timeout_seconds` | 可选的应用执行时限，与 Profile 时限取较小值。Profile 默认 600 秒 |
| `proxy` | 可选的沙箱 HTTP 代理地址，传给支持代理环境变量的程序 |

每条消息启动一次 CLI。SDK 保存成功回复和检查点，下一轮验证原生会话标识与提交标记后续接。原生上下文压缩由 CLI 负责。若需要在环境回收后继续工作，请挂载可写的 `/personal` 持久目录，否则 CLI 的 HOME 位于环境内的 `/tmp`。仅保存 SQLite 不能恢复被删除的原生会话文件。

每个会话同一时间处理一条消息。`pause`、`resume`、`interrupt` 操作当前执行，`close` 归档会话并尝试释放环境。服务重启后，未确认的执行标为 `unknown`，应用需要先核对外部操作结果。更多接口见[运行控制与分页](../docs/jobs.md)。

## 职责边界

应用选择 Agent 身份、工作目录、资源权限、协作对象和需要检索的长期记忆。SDK 接收处理后的指令、消息和挂载列表。ADX 提供执行环境。原生 CLI 直接访问授权文件和模型服务。

挂载到 `/harness-config` 的认证文件和 `/run/secrets` 下的凭据可被沙箱进程读取。传给 `session.exec` 的命令以沙箱身份运行，调用方负责授权，并与会话消息串行调度。

源码入口包括[会话 API](src/sessions/session.rs)、[检查点与执行](src/sessions/runtime.rs)、[环境绑定](src/sessions/lease.rs)、[原生 CLI 适配](src/cli.rs)。应用侧的实际调用见 [Team](../team/src/board.rs)。
