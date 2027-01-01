# Agent Eval

独立的单机测评工作台。用一套题检验一个 Agent，或让两个版本分别做相同的题。每道题都有独立的工作区、原生上下文和 ADX 环境。网页提供逐题判分、回复、用量、耗时、代码预览和 JSON 导出。

[执行代码](src/engine.rs)直接使用 [Managed Agents SDK](../managed-agents-sdk/README.md)。应用自行管理版本、题集、评分、比较和改进建议。Team 的员工、群、记忆和数据库不参与测评。

[接入案例 · 用 Managed Agents SDK 比较两版编码 Agent](../docs/eval-managed-agents.md) 从一次真实测评出发，跟踪两轮需求在同一 Session 中的执行、沙箱验收和指令改进流程。

## 跑一次测评

准备 Linux、Rust 1.95、可用的 ADX Core、[原生执行器镜像和登录目录](../docs/native.md)。在仓库根目录执行。示例中的镜像变量和登录目录变量需替换为本机实际配置。

```bash
export ADX_SERVER_ADDRESS=127.0.0.1:18444
export ADX_TLS=0
: "${ADX_TOKEN:?}" "${ACP_IMAGE:?}" "${ACP_CONFIG_PATH:?}"
export EVAL_CODEX_IMAGE="$ACP_IMAGE"
export EVAL_CODEX_CONFIG="$ACP_CONFIG_PATH"
export EVAL_STATE_DIR=/srv/agent-team/resources/eval
cargo run --locked -p agent-eval
```

1. 打开 [本机测评页](http://127.0.0.1:8790/)。首次启动自动创建一个使用原生默认模型的版本和两套示例题。
2. 点击「新建测评」，选择「代码修复 · 订单与重试」。只选一个版本即可开始。两道题分三个回合，启动真实执行器和模型。
3. 点击题名查看输入、每轮回复、判分规则和实际用量。代码题还可展开最终代码预览。点击「导出 JSON」保存此次测评的版本、题集和明细。
4. 在「Agent 版本」里复制一个版本，只改一个变量，例如工作指令或推理强度。选择同一套题、原基线和候选版本，逐题检查提升、退化和未计分项。

状态目录须为专用的绝对路径，和原生配置目录一样，须允许 ADX 在宿主机以同一路径挂载。容器版从相同的环境变量读取配置。脚本不读取 Team 配置，不清空现有数据，不替换已有容器。

```bash
cargo build --locked -p agent-eval
./scripts/docker-eval.sh build
./scripts/docker-eval.sh start
docker logs agent-eval
```

| 配置 | 含义 |
| --- | --- |
| `EVAL_CODEX_IMAGE`、`EVAL_CODEX_CONFIG` | Codex 镜像和登录目录。可用 `DSH` 或 `MCODE` 替换变量名中的 `CODEX`，至少配置一组 |
| `EVAL_STATE_DIR` | 应用独占的持久目录。不要放在 Team 的部署清理范围内 |
| `EVAL_PORT` | 默认 8790，始终监听本机回环地址 |
| `EVAL_TAILSCALE_IP`、`EVAL_TAILSCALE_DNS` | 可选。额外监听指定的 Tailscale IPv4，可同时填写完整 DNS 名 |
| `MANAGED_AGENTS_PROXY` | 可选。沙箱可达的代理地址 |
| `ADX_SERVER_ADDRESS`、`ADX_TOKEN`、`ADX_TLS` | SDK 使用的 ADX 配置。明文 HTTP 仅用于回环地址 |

**仅供可信的个人环境使用。** 工作台没有登录鉴权，拥有访问权限的人能查看测评数据、使用模型额度和提交在沙箱内执行的代码。只导入可信题集和指令。应用选择 `TrustedSandbox`，原生程序可以读取其获授权的登录目录，Codex 可以刷新凭据。测评数据库及导出的报告可包含题目、指令、回答和源代码。

## 如何判分

[输出题集](suites/answers.json)展示多轮指令和结构化输出，[代码题集](suites/agent.json)展示直接修改文件和追加需求。网页可以导入 JSON 或在已有题集上编辑并另存新版本。示例最小题集如下。

```json
{
  "name": "格式约束",
  "cases": [
    {
      "name": "提取订单号",
      "messages": ["从订单 A-125 提取编号，只输出数字部分。"],
      "judge": {"kind": "text", "expected": "125"}
    }
  ]
}
```

同一道题的消息在同一个 Session 中依次发送。最终回合决定判分。中间回复和耗时可查看。每次测评对每种配置、每道题只执行一次，按题交替执行版本。一次只运行一个测评或改进任务。

| 判分器 | 判定方式 |
| --- | --- |
| `text` | 去掉首尾空白后严格文本匹配，区分大小写 |
| `json` | 整条回复必须能解析为 JSON 并与 `expected` 结构相等。对象键顺序不影响结果 |
| `javascript` | 在 `/work/solution.mjs` 写入 `starter`。要求实现命名导出 `solve(input)`，每项 `checks` 给出 `name`、`input` 和 `expected`。全部匹配才算通过 |

代码题在 Agent 完成后调用 `session.environment().exec()`，由同一个沙箱里的 Node.js 依次执行测试输入。评分器将实际返回的 JSON 值取回应用比较，期望值不随测试指令发送。镜像需要 Node.js 和 `timeout`。单题测试进程限时 8 秒。测试输入编码后的命令受 SDK 2048 字节限制，过大的输入在创建题集时拒绝。程序的结果需能放进 SDK 命令输出末尾 8000 字符内。此示例没有对抗作弊的独立判题沙箱。

- 通过率为通过数除以有效判分数。答错计入分母，执行错误、超时、取消、结果未知和未执行的题不计入。两侧均有效才对比变化。
- 总耗时累加已结束试题的耗时，含准备、模型交互、判分和环境释放。工具次数按 SDK 首次工具事件统计。Token 用量来自执行器的输入和输出报告，缺失显示为 `—`。不同执行器的计量口径可能不同。
- 应用保存每轮回复的前 8000 字符和最终代码的前 7200 字节供展示。判分使用原始回复或沙箱测试结果。执行器默认模型可能随配置变化，报告记录每轮实际返回的模型标识。
- 每条消息设定 240 秒执行上限。点击停止会请求中断并停止后续派发，已开始的工作可能需要时间收尾。应用不自动重试结果未知的请求。

## 由失败样本改进指令

当某一版本有答错的题时，点击「根据错题改进指令」。应用用同一执行器和模型开一个独立的编辑会话，传入原指令、失败题面、回答、最终代码预览和失败原因，省略标准答案与测试输入。传给编辑会话的记录最多 9000 字符。生成的候选沿用原模型、执行器和推理强度。执行故障不会触发指令优化。

候选只保存在 Eval。先检查新指令，再点「对比复测」。在同题复测之外，建议用未参与改进的留出题集复核，防止候选只适应了已见样本。在完整判分的双版本报告中，只有左侧仍为当前基线时才可手动采用右侧版本。采用只改变下次测评的默认选择。应用没有自动训练权重，也不会改写 Team 的员工配置。

若要比较模型，固定执行器、题集、指令、推理强度和工具环境，仅改变模型 ID。结果依然包含执行器的系统提示、工具策略和上下文处理。直接测模型 API 的问题需要单独设计实验。

## 状态和接口

- `catalog.json` 以原子替换保存版本、题集、测评和候选记录。版本和题集只追加。启动时把未完成任务标记为中断，保留已获得的结果。
- `eval-sessions.db` 保存 SDK 会话与事件，`eval-bindings/` 保存该库的环境绑定和原生状态。每题结束尝试 `session.close()`。服务重启尝试释放残留绑定。
- `work/<随机 ID>/` 持久保存各题的独立工作区。只给该题的沙箱挂载对应目录。工作区、历史和原生状态不会随环境释放自动删除。此版面向单机小规模实验，页面轮询完整结果。

HTTP API 的题集、Agent 和测评编号使用从 0 开始的数组下标。页面的 V1 和 #001 对应下标 0。下列示例会发起真实测评。

```bash
curl -fsS http://127.0.0.1:8790/api/state
curl -fsS -H 'Content-Type: application/json' -d '{"suite":0,"agents":[0]}' http://127.0.0.1:8790/api/runs
```

| POST 路径 | JSON 请求 |
| --- | --- |
| `/api/agents` | `{"name":"复核版","adapter":"codex","model":"","reasoning_effort":"","instructions":"交付前检查边界条件。"}` |
| `/api/suites` | 完整题集 JSON |
| `/api/runs` | `{"suite":0,"agents":[0,1]}`，也可只传一个版本 |
| `/api/improve` | `{"run":0,"agent":0}` |
| `/api/stop`、`/api/promote` | `{"run":0}` |

查看 `GET /api/state` 中的 `job`、`runs` 和 `agents` 跟踪异步结果。运行本地测试无需模型凭据。

```bash
cargo test --locked -p agent-eval
node --test eval/tests/ui.mjs
```
