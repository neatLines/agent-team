# Agent Team

基于 ADX Core 的单机 AI 开发团队。Team 将多个原生 Coding Agent 组织成可以私聊、组群、点名协作和跟踪进度的工作台。[Agent Eval](eval/README.md) 用独立会话测评 Agent 和比较指令版本。[Agent Lab](lab/README.md) 通过 Managed Agents SDK 让 Coding Agent 编写策略，在 ADX 沙箱中仿真评分。

| 目标 | 从这里开始 |
| --- | --- |
| 部署工作台、创建员工、配置资源、协作交付 | [Team 使用与部署](team/README.md) |
| 自定义实验任务、规则和评分方式，或从贪吃蛇示例开始 | [Agent Lab](lab/README.md) |
| 运行 Agent 测评、比较模型或执行器、从失败样本生成候选指令 | [Agent Eval](eval/README.md) |
| 在自己的应用里注册 Agent、管理会话和运行 CLI | [Managed Agents SDK 接入指南](managed-agents-sdk/README.md) |
| 理解 SDK 的职责、会话状态和恢复保证 | [Managed Agents SDK 设计](managed-agents-sdk/DESIGN.md) |
| 理解环境、原生会话、记忆和文件的生命周期 | [架构设计](docs/architecture-v0.1.md) |

## 设计思路

假设一名开发者上午让 Codex 修改代码，下午请 DSH 独立复核，第二天再让 Codex 根据意见继续修改。我们希望第二天还能接着工作，复核人能看到同一份交付，而两次操作之间无需让两个 CLI 一直运行。

这要求把三件事分开管理。**Team 决定谁和谁协作，Managed Agents SDK 负责下一条消息如何接续，ADX Core 负责运行时需要的计算环境。** 员工身份可以跨项目复用，会话可以跨进程延续，环境可以在空闲时暂停。

### 为什么把完整的 Agent 放进 ADX

我们借鉴了 [Claude Managed Agents 对 Session、Harness 和 Sandbox 的划分](https://www.anthropic.com/research/managed-agents)。Harness 是组织模型上下文、驱动工具调用的程序。Anthropic 将它与工具沙箱分开，平台可以独立管理智能体的执行循环。本项目需要复用多种现成的 Coding Agent，因此选择让原生 CLI 与工具在同一个 ADX 环境里运行。

这样，CLI 能直接使用自己的登录方式、插件、Shell 和文件系统。接入新执行器时，主要适配镜像、命令行、会话续接和输出事件。代价是首次推理需要等待环境就绪，沙箱程序可以读取已挂载的凭据，平台也只能观测 CLI 实际上报的内部活动。

### 为什么抽出独立 SDK

自动检视程序和多人协作工作台都需要恢复会话、避免重复提交、控制执行和释放环境。把这些能力放进进程内 SDK，其他 Rust 应用就能直接使用，也免去了单机部署时额外维护一个服务。当前会话库由单进程独占，同一数据库不能由多个服务实例并发接管。

### 运行架构

```text
浏览器
  ├─ Team :8787（员工、群聊、授权、记忆和任务）
  │   └─ Managed Agents SDK → sessions.db
  ├─ Agent Eval :8790（题集、版本、测评、判分和改进）
  │   └─ Managed Agents SDK → eval-sessions.db
  └─ Agent Lab :8791（策略编写、仿真和回放）
      └─ Managed Agents SDK → lab.db

三个应用各自通过 SDK 调用 ADX Core
  └─ 独立的 ADX 环境 → Execd → 原生 CLI → 模型服务
       ├─ /agent-state  当前会话的原生状态
       └─ /work         该会话的工作区
```

Cargo 工作区的依赖方向为 `team → managed-agents-sdk`、`agent-eval → managed-agents-sdk` 和 `agent-lab → managed-agents-sdk`。三个应用分进程运行，各自持有 SDK 会话库和环境绑定。目前通过 ACP 支持 Codex、DSH 和 MiniMax Code。继续阅读 [Team 如何组织协作](team/README.md#协作设计) 和 [SDK 如何恢复会话](managed-agents-sdk/README.md#会话设计)。

## 使用前须知

- 仅在可信个人网络使用。Team 无登录认证，可访问工作台的设备能发起真实模型调用。授权的沙箱程序可读取挂载的凭据。
- 首次使用可参考 [Team 单机准备](team/README.md#单机准备)，再运行 `./scripts/local-web.sh`。Docker 的 `deploy` 命令会清空工作台数据和托管目录，详见 [Docker 部署](team/README.md#用-docker-运行-team)。
- 测评应用默认在本机 8790 端口提供网页。参考 [Agent Eval 的配置和判分规则](eval/README.md)。
- 单独验证 SDK 可运行[两轮会话示例](managed-agents-sdk/examples/session.rs)。使用真实模型前需配置 ADX、镜像和原生凭据。

## 开发检查

在仓库根目录使用 Rust 1.95 和 Node 24。以下测试无需 ADX 或模型凭据。

```sh
cargo fmt --all -- --check
cargo test --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
node --test team/tests/*.mjs eval/tests/*.mjs lab/tests/*.mjs
bash team/tests/paths.sh
```

真实环境验证另见 [原生执行器](docs/native.md)、[会话控制](docs/jobs.md) 和 [代码交付验收](docs/check-delivery.md)。

## 许可协议

本仓库采用 [MIT + NO CLAUDE License（MITNC-1.0）](LICENSE)。许可允许符合条件的使用者进行商业使用、修改和再分发，并排除第 2 节定义的主体。完整的授权范围和再分发条件见许可原文。
