# Agent Team 与内嵌 Managed Agents SDK

在 Team 里创建员工，选择已有执行器，然后私聊或拉群。用户只需决定让谁参与、交付什么、何时验收。首次点名时 Team 自动创建会话，SDK 按需申请 ADX 环境。

仓库根目录是 Cargo 工作区。[Team](../team/README.md) 直接依赖 [Managed Agents SDK](../managed-agents-sdk/README.md)。两个 Rust 包编译到同一个 Team 进程中。其他 Rust 应用可以单独使用 SDK 的会话接口，无需引入员工或群聊模型。

关于 Session 与原生上下文的关系、输入状态机及恢复保证，见 [Managed Agents SDK 设计](../managed-agents-sdk/DESIGN.md)。

SDK 通过 ADX HTTP 接口申请环境和管理挂载，通过 Execd 直接运行原生 CLI。Team 为员工指定执行器、可选的模型 ID 和原生配置目录。留空模型 ID 时沿用执行器原生选择。

ACP 协议和进程控制位于 `managed-agents-sdk/src/acp.rs`。技能目录按授权动态挂载。

## 并列应用 Agent Eval

[Agent Eval](../eval/README.md) 是另一个独立的 Rust 服务。浏览器访问 8790 端口，服务直接嵌入 Managed Agents SDK 并连接 ADX Core。Team 和 Eval 可以共用同一套 ADX 与执行器镜像，分别持有各自的会话库、环境绑定和业务数据。

Eval 将每个版本映射到独立的 Agent 定义。每道题和每个版本的组合创建一个 Session，追问沿用该会话，代码验收使用现有环境的命令接口。判分规则、题集、版本对比、改进建议和基线选择归 Eval。SDK 只提供执行、事件、用量和生命周期能力。

## 00　部署视图

```text
浏览器（本机或个人 Tailscale）
  │ HTTP / SSE  :8787
  ▼
Team Server（Docker，Rust 进程）
  ├── Team 业务与 Web UI ─────────── team.db
  └── Managed Agents SDK（Rust 库）
       ├── sessions ───────────── sessions.db 和 .agent-env/
       └── ADX 客户端与 ACP 适配
            └── 本机 ADX Core :18444 ← 宿主目录挂载
                 ├── 会话 A 的环境 → Execd → DSH ACP → 模型服务
                 ├── 会话 B 的环境 → Execd → Codex ACP → 模型服务
                 ├── 会话 C 的环境 → Execd → Codex ACP → 模型服务
                 └── 会话 D 的环境 → Execd → MiniMax Code ACP → 模型服务
```

图中端口为示例。Team 内嵌 SDK，ADX Core 独立部署。每次回复结束后 CLI 退出。Docker 部署使用宿主网络，数据库和环境绑定保存在 `$TEAM_HOME/team/state`。可选的对象存储独立运行。

沙箱需要代理时，可将 `MANAGED_AGENTS_PROXY` 设为沙箱可达的 HTTP 代理地址。回环请求直连，该设置仅对支持代理环境变量的程序生效。

| 位置 | 对外入口 |
| --- | --- |
| Team | 本机与选定的 Tailscale IPv4，直接提供 Web 和业务 API |
| ADX 与对象存储 | 本机回环地址 |
| 沙箱内 CLI | 使用 stdin 和临时 JSONL，通过 ADX Execd 传输，无额外监听端口 |

## 01　两层分工

| 能力 | 负责人 |
| --- | --- |
| 员工、职位、项目角色、群聊路由、项目进度展示 | Team |
| 记忆文件管理、定时汇报、目录、凭据和技能管理、授权合并 | Team |
| Agent 与 Profile、Session、消息事件、检查点、环境绑定和超时控制 | SDK sessions 模块 |
| 环境操作、挂载传递、CLI 启停和原生事件解析 | SDK |
| 模型交互、原生会话、可用工具的调用 | 选定执行器 |
| 隔离、启动、空闲暂停、恢复和回收 | ADX Core |

负责人按群指定，负责协调和交付。用户未点名时由负责人处理。任意两名群成员可通过 MCP 直接通信，结果回传给请求者。Team 对员工消息排队，空闲时通过 ACP 唤醒收件人。只有用户消息可插话。负责人无需独占一个常驻环境。参见[群协作](meeting.md)。

| 可观测范围 | 运行页能看到什么 |
| --- | --- |
| Team 分派给其他员工 | 各自独立的运行记录 |
| 沙箱内 | CLI上报的文本、用量和工具事件 |

当前没有实现统一的原生 Subagent 协议。执行器内部未上报的子任务没有独立的 SDK 身份。

## 02　一个员工如何同时参与多个群

```text
员工 Max（配置可复用）
  ├── 私聊 Max     → Session 1 → 环境 A
  ├── 项目群 X     → Session 2 → 环境 B
  └── 项目群 Y     → Session 3 → 环境 C
员工 Eva
  └── 项目群 X     → Session 4 → 环境 D
```

| Team 对象 | 会话映射 |
| --- | --- |
| 员工 | Agent 和 Profile，含执行器和可选模型 ID，配置目录与技能由 Team 授权 |
| 群与成员的组合 | 一个 Session，同时运行一个推理请求，不同成员可并行 |
| 一次成功回复 | 一个回复事件和下一轮使用的检查点 |
| 群任务清单 | 群共享目录内的 TASKS.md，展示时读取 |

工作台按事件顺序展示群内讨论。员工各自续接原生会话，Team 不维护按成员回放历史的游标，也不将他人讨论补入提示词。负责人通过固定 ID 接收一次职责说明。此前已进入原生会话的内容仍由执行器保留。

## 03　会话与环境

创建员工和项目群时，Team 分别在 `/personal/AGENTS.md` 和 `/shared/AGENTS.md` 创建可编辑的默认指南。员工资料和群设置可以编辑或恢复默认，保存后写入原目录。编辑器重新打开时读取磁盘版本，若编辑期间文件已被修改，保存冲突时应重新打开。Agent 也能直接修改可写目录中的指南，已打开的会话需再次读取才能看到变化。

新建原生会话时，Team 将员工身份、群信息、目录和指南路径作为首条用户消息的前缀。指南正文由执行器按需读取。续聊只投递当前收件人的消息，不附带群聊历史。指令未变时不会重复发送。入职信息或目录说明有变化时，下一条主消息带上更新后的指令。

Team 聊天使用 `session.send_interactive` 追加指令和接收进度。Team 负责按成员排队、投递群协作消息及唤醒收件人。SDK 保存 Profile 快照、会话事件、检查点和输入结果。Team 在主消息开始前显式刷新快照，切换执行器需要用户确认新建原生上下文。Team 发送前核对员工、角色和资源的最新配置，内容相同时沿用会话设置。Harness 按模型接口需要构造上下文。

暂停、继续和停止只指定 Session ID。停止中断当前回复并保留已完成的消息记录。下一条消息沿用 Team 会话。原生状态未成功提交时将建立新的 CLI 会话。

| 时机 | 动作 |
| --- | --- |
| 首轮 | 分配环境绑定，用 process.start 启动 ACP 执行器，通过 process.send_stdin 分帧写入 JSON-RPC，回复结束后发送 EOF |
| 运行中 | SDK 用 process.poll 获取状态，file.read_chunk 读取增量事件，原生 CLI 直接请求模型服务 |
| 成功 | 持久化结果和检查点，清理临时输出，不发空闲保活 |
| ADX 空闲暂停 | 下一轮通过业务请求唤醒，复用环境，重新启动 CLI 并传入原生会话 ID |
| 环境过期、执行器、镜像、主目录或挂载变化 | 重新挂载目录，同一执行器尝试续接已有原生会话 |
| Team 归档或删除 Session | 尝试释放绑定环境 |

`TEAM_IDLE_SECONDS` 默认 180，`TEAM_PAUSE_TTL_SECONDS` 默认 86400。自动暂停由 ADX 决定，实际观察时间包含扫描延迟。运行页的手动暂停作用于沙箱内 CLI 进程组，已发出的操作可能继续。中断后无法确认的运行会标记为 unknown，避免自动重复执行。详见[运行控制](jobs.md)。

| 执行器 | 生命周期和当前能力 |
| --- | --- |
| Codex | codex-acp 调用 Codex App Server，共用登录目录，各会话历史分开保存 |
| MiniMax Code | mcode acp 从只读配置目录读取 config.yaml |
| DSH | dsh --profile acp 加载 Cordis 配置 |

CLI 从 `/harness-config` 读取原生配置，直接请求模型服务，管理系统提示词、工具调用和历史压缩。SDK 根据应用传入的镜像、超时和挂载配置管理执行，记录事件与检查点。见[镜像与原生续接](native.md)。

## 04　数据和记忆

| 数据 | 生命周期 |
| --- | --- |
| team.db | 员工、群消息、资源登记、授权和定时汇报 |
| sessions.db | Profile 快照、输入和事件历史、原生会话检查点、环境键 |
| .agent-env/ | 环境键对应的 ADX 实例、镜像、挂载配置和使用状态 |
| `$TEAM_MOUNT_ROOT/native` | SDK 管理的原生状态，每次只挂载当前上下文到 `/agent-state` |
| 沙箱 | 进程与临时文件随环境回收 |
| 宿主目录 | 真实文件按员工、群、会话或显式授权共享，环境重建后仍可使用 |

Team 提供角色、文件位置和定向消息。原生 CLI 管理会话历史，员工按需读写个人与群目录下的 `MEMORY.md`。见[记忆文件与定时汇报](automation.md)。

### 单机资源

新任务建新群。创建员工时分配个人目录 `/personal`，建群时分配共享目录 `/shared`。每个 Session 首次执行时分配独立的 `/work`。

附加资源分为目录、凭据和技能。技能目录只读挂载到 `/skills/<目录名>`，执行器通过 `~/.agents/skills` 发现技能。Team 按员工和群合并授权，同一目录只读优先。Workspace 是运行时生成的工作目录和挂载列表。SDK 向 ADX 传递通用配置，执行器直接使用挂载路径。见[资源与会话工作目录](resources.md)。

```text
员工授权 ─┐
群授权   ─┘─ Team → WorkspaceSpec {cwd, mounts} → SDK → ADX
              $TEAM_HOME/resources/external/demo ←── /workspace/5
```

凭据通过只读目录挂载。例如 `GH_TOKEN` 的值保存在 `/run/secrets/GH_TOKEN/value`，沙箱内的执行器适配器在调用 Shell 和测试命令时注入同名环境变量。授权使用凭据意味着沙箱内的程序可以读取它。API 列表和工作区配置只包含名称、路径等元数据。输出中的明文替换不能防止程序复制或变换凭据。

每次开发部署清空 Team 状态和 `$TEAM_HOME/resources/managed` 内的目录与凭据。外部文件保留，指定的默认配置目录会自动注册，其他外部目录需要重新注册和授权。普通进程重启保留数据。

## 05　代码交付

在群聊中指定开发目标。员工使用原生工具修改和测试，通过关联回复回传交付位置、测试结果或阻塞项。负责人维护共享清单。详见[群聊开发与复测](coding.md)。

## 06　部署和验证边界

| 检查 | 单机验收要点 |
| --- | --- |
| Codex、DSH、MiniMax Code | 用真实模型分别读写目录，检查自动暂停和唤醒后的环境 ID |
| 配置变化 | 修改目录权限，确认下一轮新建环境并应用新授权 |
| 群聊 | 分别点名两位员工，检查独立会话和共享目录内的变更 |
| 代码交付 | 核对宿主文件变化、独立复测、群内交付和清单更新 |

仅供可信个人网络。Team 无登录认证，可访问工作台的设备可以读取聊天和发起模型调用。尚未验证多机调度、断电恢复和高可用。SQLite 由单进程独占。见[启动配置](../team/README.md)和[验收方法](check-delivery.md)。

## 07　设计参考

会话与执行环境分离的设计参考 Anthropic 的 [Scaling Managed Agents with stable interfaces](https://www.anthropic.com/research/managed-agents)。本地采用嵌入式 SDK、第三方执行器与 ADX Core。团队角色、定向消息和长期记忆属于 Team 业务约定。
