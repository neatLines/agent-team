# Agent Eval 如何用 Managed Agents SDK 比较两版编码 Agent

给 Codex 加一条“交付前用断言自测”的工作指令，能提高代码修复的通过率吗？我们用[订单去重和重试策略](../eval/suites/agent.json)做了一次对照实验。两版都通过了两道题，增加指令的版本多用了 2,031 个 token 和约 19 秒。这个样本还不足以支持更换基线。

这次实验要同时做到两点。换一道题时，Agent 应该从干净的文件和上下文开始。同一道题临时追加需求时，Agent 又应该记得刚才的约束，能接着修改已有代码。**Eval 把一次“某个版本做某一道题”定义为一个 Trial，为它创建一个 SDK Session。题内的每轮需求都发给这个 Session。**

## 从一次测评看对象关系

下面是测评 `#002` 的实际执行顺序。编号来自这次运行，复跑时会变化。

```text
Eval Run #002  代码修复 · 订单与重试
├─ 订单去重
│  ├─ V1  candidate-0  →  Session 3  →  input-0            →  3 项检查通过
│  └─ V2  candidate-1  →  Session 4  →  input-0            →  3 项检查通过
└─ 重试策略 · 需求追加
   ├─ V1  candidate-0  →  Session 5  →  input-0 → input-1  →  6 项检查通过
   └─ V2  candidate-1  →  Session 6  →  input-0 → input-1  →  6 项检查通过
```

两版 Agent 各做两道题，共 4 个 Trial、4 个 Session、6 次 `send`、4 次最终判分。一次 `send` 可以包含多次模型推理和工具调用。两版读写的路径都叫 `/work/solution.mjs`，但每个 Trial 挂载独立的宿主机目录。

| 谁负责 | 本例中的工作 |
| --- | --- |
| [Eval 应用](../eval/src/catalog.rs) | 保存版本、题集和测评记录，决定哪些消息属于同一道题，准备初始文件，判分并对比结果 |
| [Managed Agents SDK](../managed-agents-sdk/DESIGN.md) | 保存 Agent 配置和 Session 快照，管理 ADX 环境绑定，启动原生执行器，续接原生会话，记录消息和事件 |
| ADX Core 与 Execd | 提供沙箱、挂载和进程执行能力，承载原生执行器和验收命令 |
| 原生 Codex | 使用自己的登录配置调用模型、操作文件，维护原生上下文 |

`Run` 在这里是 Eval 的测评记录。Eval 进程直接链接 Rust SDK，启动时打开一个 `Client`，整个测评复用它。执行路径不经过 Team，也无需另起 Managed Agents 服务。

## 复现实验

1. 按 [Eval 快速开始](../eval/README.md#跑一次测评) 配置 ADX、Codex 镜像及登录目录，打开[本机工作台](http://127.0.0.1:8790/)。启动测评会消耗真实模型额度。
2. 在「Agent 版本」中选一个无附加指令的 Codex 版本作为 V1。点「查看与复制」创建 V2，保持执行器、模型和推理强度不变，只改工作指令。
3. 在「新建测评」中选「代码修复 · 订单与重试」，依次选择 V1 和 V2。完成后点「重试策略 · 需求追加」，查看两个版本的两轮回复、最终代码和判分结果。

V2 的工作指令由实验者手写。

> 先归纳验收条件和边界情况，再做最小改动。交付前用本地断言验证全部要求，并用一句话说明实际验证的结果。

页面向 `POST /api/runs` 提交下面的请求体。API 下标从 0 开始，示例假设题集和版本位置与本例相同。已有数据的实例可先查 `GET /api/state` 的 `suites` 和 `agents`。

```json
{"suite": 1, "agents": [0, 1]}
```

[HTTP 入口](../eval/src/main.rs)调用 `Catalog::start`，先按题目、再按版本生成 `Run.rows`，返回测评下标。后台的 [`run_job`](../eval/src/engine.rs) 逐行执行。再次测评会新建记录，每道题从初始代码重新开始。

## 把一个 Trial 接到 SDK

以 V1 的重试策略题为例，调用方要选定三个不同作用域的标识。

| 作用域 | SDK 字段 | 本例取值与复用规则 |
| --- | --- | --- |
| 版本 | `Agent.id` | `candidate-0`，两道题都用它，`Profile` 保存该版本的执行器、模型、推理强度和指令 |
| 一次答题 | `SessionInput.request_id` | 由 Eval 为每个 Trial 生成 UUID，同时用作工作区目录名。复测时重新生成 |
| 一轮输入 | `Message.request_id` | 同一 Session 中依次用 `input-0` 和 `input-1`。其他 Session 可以从 `input-0` 重新编号 |

[应用启动时](../eval/src/main.rs)用 `Client::open_with_config` 打开 `eval-sessions.db`，将镜像和环境绑定目录 `eval-bindings` 交给 SDK。Eval 自己保存 `catalog.json`，通过 `Trial.session` 关联 SDK 记录。这些路径都在 `EVAL_STATE_DIR` 下。

下面的 Rust 函数可放在 `agent-eval` 包的内部模块中。它使用应用已有的 `AgentSpec`、`Case` 和 `Trial`，只保留 JavaScript 题的执行路径。`root` 是已初始化的状态目录，`config_dir` 来自对应执行器的登录目录配置。完整的[执行引擎](../eval/src/engine.rs)还会处理停止请求、保存每轮回答、采集工具事件和代码预览。

```rust
use crate::catalog::{AgentSpec, Trial};
use crate::grade::{Case, Judge, Verdict};
use managed_agents_sdk::sessions::{
    Agent, Client, Message, Mount, Profile, SessionConfig, SessionInput,
    WorkspaceSpec, config_mount,
};
use std::{error::Error, fs, path::Path};
use uuid::Uuid;

async fn evaluate_code(
    client: &Client, root: &Path, config_dir: &str,
    spec: &AgentSpec, case: &Case, row: &mut Trial,
) -> Result<Verdict, Box<dyn Error>> {
    let Judge::Javascript { starter, .. } = &case.judge else {
        return Err("需要 JavaScript 代码题".into());
    };
    let cmd = case.judge.command().ok_or("缺少验收命令")?;

    // 同一个版本跨题复用 Agent 身份，新 Session 取得当前 Profile 快照。
    let id = format!("candidate-{}", row.agent);
    client.register(&Agent { id: id.clone() }).await?;
    client.configure(&id, &Profile {
        adapter: Some(spec.adapter.clone()),
        model: spec.model.clone(),
        reasoning_effort: spec.reasoning_effort.clone(),
        instructions: spec.instructions.clone(),
        ..Default::default()
    }).await?;

    // 每个 Trial 只在开题时准备一次文件。
    let key = Uuid::new_v4().to_string();
    let path = root.join("work").join(&key);
    fs::create_dir(&path)?;
    fs::write(path.join("solution.mjs"), starter)?;
    let settings = SessionConfig {
        workspace: WorkspaceSpec {
            cwd: "/work".into(),
            mounts: vec![
                config_mount(&spec.adapter, config_dir).ok_or("未知执行器")?,
                Mount {
                    source: path.to_string_lossy().into_owned(),
                    target: "/work".into(),
                    readonly: false,
                },
            ],
        },
        ..Default::default()
    };
    if !client.doctor(&id, &settings).await?.passed() {
        return Err("环境预检失败".into());
    }
    let session = client.session(&SessionInput {
        agent_id: id, request_id: key,
    }).await?;
    row.session = Some(session.id);

    // 在同一 Session 中追加需求，最后一次回复后才验收。
    let outcome: Result<Verdict, Box<dyn Error>> = async {
        session.configure(&settings).await?;
        for (i, prompt) in case.messages.iter().enumerate() {
            let msg = Message::new(format!("input-{i}"), prompt);
            session.run(&msg).await?.wait().await?;
        }
        let output = session.environment().exec(cmd).await?;
        Ok(case.judge.code(output.exit_code, &output.stdout))
    }.await;

    // 配置、发送或验收出错时也尝试关闭，单独记录清理结果。
    row.cleanup_error = session.close().await.is_err();
    outcome
}
```

如果 `doctor` 预检失败，Eval 会记录执行错误并跳过 Session 创建。预检通过后，SDK 在首次发送时准备实际环境。登录配置挂到 `/harness-config`，SDK 为原生会话准备独立的 `/agent-state/home`。共享同一个登录目录的两个版本仍各自维护会话历史。

## 跟踪 Session 5 的两轮需求

第一轮要求 Agent 修改 `solve`。只有状态码为 429 或 500 至 599，且 `attempt` 是 1 至 3 的整数时才允许重试。第二轮只发送下面这段追加需求。

> 需求追加。保留上一条的全部条件，但如果请求对象里 method 是 POST（不区分大小写）且没有非空字符串 idempotencyKey，则一律返回 false。只含空白的 key 也算空。请将最终实现写入原文件。

Eval 等第一轮 `send` 返回后，再调用一次 `send`。它不用拼接上轮回复，也不用重新写入初始代码。每条主消息都会启动新的 CLI 进程，SDK 根据原生检查点和执行器能力，通过 ACP 的 `session/resume` 或 `session/load` 续接。SDK 的 `Session::resume(request_id)` 用于恢复一条暂停中的消息，正常追加需求无需调用。

每次 `send` 返回后，Eval 从 `response.output` 读取 `answer`、`model`、`usage` 和 `duration_ms`，保存到 `Trial.turns`。这些记录供报告展示，下一轮对话由原生执行器续接。

Session 5 和 6 都留下了以下关键事件，已省略工具调用和过程消息。

```text
input-0   environment_ready  reused=false  workspace=mounted
          context_created → prompt_sent → completed
input-1   environment_ready  reused=true   workspace=same_mount
          context_resumed → prompt_sent → completed
          〔Eval 验收最终文件〕
          closed
```

这三条信息回答不同的问题。

| 证据 | 能确认什么 |
| --- | --- |
| `context_resumed` | 原生执行器续接了上轮会话。单看“保留上一条”这句回复无法确认这一点 |
| `workspace=same_mount` | 当前工作目录的挂载和上次相同。文件内容是否正确仍需执行测试 |
| `reused=true` | 这次复用了 ADX 环境。环境复用本身无法证明对话历史已恢复 |

应用内可用 `client.get_session(id)?` 找到会话，再用 [`session.events_after(cursor)`](../managed-agents-sdk/src/sessions/events.rs) 分页读取事件。Eval 用它统计工具调用，只数 `Tool` 事件中 `update` 不为 `true` 的记录。`GET /api/state` 返回测评明细，不包含这份完整的 SDK 事件流。

## 怎么验证 Agent 真的修好了代码

以订单去重为例，初始实现把所有已付款记录直接相加。题意要求先按订单 ID 取最后一条记录，再统计已付款总金额。先过滤未付款记录会丢掉后续取消付款的信息。

| 验收输入 | 初始实现 | 期望结果 |
| --- | ---: | ---: |
| 空数组 | 0 | 0 |
| a 已付 120，随后改为未付 | 120 | 0 |
| a 已付 31，b 已付 12，a 更新为已付 17 | 60 | 29 |

1. 最后一条消息完成后，Eval 通过 `session.artifacts().preview("solution.mjs", 7200)` 读取共享目录中的代码预览，再用 `session.environment().exec(...)` 在原沙箱执行[判分器](../eval/src/grade.rs)生成的 Node.js 命令。命令带有测试输入，期望值留在 Eval 进程。
2. Node.js 在 `/work` 中导入 `solution.mjs`，依次调用 `solve`。Eval 检查退出码和标准输出最后一行的 JSON 数组。订单题必须得到 `[0, 0, 29]` 才通过。重试题在第二轮结束后一次检查六项，覆盖原始条件和追加条件。
3. Eval 得到判分后调用 `session.close()` 归档会话并尝试释放环境，再记录整题耗时。释放异常单独记录为 `cleanup_error`。宿主机的 `work/<uuid>` 目录和测评记录仍可供排查。

这里使用 `TrustedSandbox`，作答和验收共享执行环境，适用于可信的开发测评。仅把期望值留在外部，无法防止恶意代码干扰验收。对于[文本和 JSON 题](../eval/suites/answers.json)，Eval 直接比较最后一轮的完整回答，不执行 Node.js。

## 怎么读报告

下表来自测评 `#002`。两个版本均使用 Codex 的默认模型和推理强度，六次回复上报的模型均为 `gpt-6.3-astra`。复跑时请核对报告中的实际模型，执行器默认值可能变化。

| 版本 | 通过题数 | 订单去重 | 重试策略 | 合计耗时 | 输入与输出 token | 工具调用 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| V1 默认指令 | 2/2 | 20.330 秒 | 43.379 秒 | 63.709 秒 | 7,184 | 6 |
| V2 追加自测指令 | 2/2 | 28.824 秒 | 54.049 秒 | 82.873 秒 | 9,215 | 8 |

[报告](../eval/web/eval.js)按题统计通过率，分母只含 `passed` 和 `failed`。耗时包括准备、执行、验收和关闭环境。用量缺失时，页面显示横线。下列情况的处理不同。

| 情况 | 记录 | 计入通过率 |
| --- | --- | --- |
| 检查项不匹配，或被测代码超过 8 秒 | `failed` | 是 |
| 镜像缺少 Node.js 或 `timeout` | `error` | 否 |
| SDK 单条消息触发应用配置的 240 秒超时 | `timed_out` | 否 |
| 结果未知、取消或未执行 | `unknown`、`cancelled` 或跳过 | 否 |

在本机可用下面的只读查询核对最近一次已完成的双版本测评。`session` 对应上面的 SDK 会话编号，`turns` 是已保存的回复数。

```bash
curl --noproxy '*' -fsS http://127.0.0.1:8790/api/state |
  jq '. as $db | [.runs[] | select(.status == "completed" and (.agents | length) == 2)]
    | last | select(. != null) | . as $run | .rows[]
    | {version: (.agent + 1), task: $db.suites[$run.suite].cases[.case].name,
       session, turns: (.turns | length), verdict: .verdict.kind, elapsed_ms, tool_calls}'
```

两道题都已通过，当前题集无法区分两版的正确率。单次耗时还会受环境准备和模型延迟影响。下一步可以加入更难的题，固定模型后重复测量，再决定是否值得增加自测要求。

## 有错题时，如何用另一个 Session 改进指令

本次没有错题，所以没有触发指令改进。假设另一轮中 V1 未通过「取消付款」，可以在已完成的报告里选择「根据错题改进指令」。

1. [`Catalog::improve`](../eval/src/catalog.rs) 只收集 V1 的 `failed` 样本，将原指令、题目消息、末轮回答、代码预览和失败原因整理成输入。它不附带判分器的测试输入和参考答案，也不会拿环境错误改写指令。
2. [`run_job`](../eval/src/engine.rs) 使用 `editor-0` 创建独立 Session，沿用 V1 的执行器、模型和推理强度。编辑者的 Profile 留空工作指令，原指令作为待分析的材料传入。返回的有效指令保存成新版本，V1 保留。
3. 选择「对比复测」，让候选版本从干净的工作区重新答题。建议再用一套没有参与改进的题做验证，检查候选是否只适应了已知错题。
4. 双版本测评完成、每题都有有效判分且排在首位的版本仍是当前基线时，用户可以手动采用候选版本。Eval 不会自动判断胜负。采用操作只更新 Eval 的基线选择，不改变 Team 员工配置或模型权重。

整条改进流程复用同一组 SDK 能力。Eval 通过选择输入、工作区和验收方式，让一个 Session 做题，让另一个 Session 分析错题。版本是否值得保留，由应用依据对照实验结果和用户选择决定。
