# Managed Agents SDK 会话控制与 Team 接口

每个 Session 同时处理一条消息。应用用 `client.session` 创建或打开会话，也可以用 `client.get_session(id)` 取回会话。

- `session.configure(&config)` 持久化工作区和指令。配置变化时需要会话空闲。
- `session.send(&message)` 等待回复。`session.send_stream(&message)` 返回 Tokio 通道，推送最新文本、工具和状态快照，终态后关闭。丢弃接收端不会停止推理。
- `session.exec(command)` 向已有的空闲 ADX 环境发送命令，返回环境 ID、命令、退出码和输出。调用方应按会话串行调度命令与消息。
- `session.events()` 返回前 100 条成功回复。`session.events_after(Some(&request_id))` 读取该请求后的下一页。请求 ID 由调用方提供，用于幂等和消息关联。同一请求重复发送时，输入和上下文必须一致。
- `session.pause()`、`session.resume()` 和 `session.interrupt()` 作用于会话当前处理的消息。空闲时返回冲突。停止保留历史，`session.close()` 则归档会话并释放环境。

Team 通过 `GET /api/activity` 订阅最近的活动快照。控制接口为 `POST /api/sessions/{id}/pause`、`POST /api/sessions/{id}/resume` 和 `POST /api/sessions/{id}/interrupt`，只需要会话 ID。重启后不会自动重发未完成的消息。

## 暂停、取消和超时

- 正常运行时为 `pending`。在此状态请求暂停，状态经 `pausing` 到 `paused`。待 `paused` 后请求继续，状态经 `resuming` 回到 `pending`。请求成功表示已收到请求，若同时结束，以最终查询为准。无效状态转换返回冲突错误。
- SDK 通过 Execd 核对进程标识并在 Linux 沙箱内向 CLI 进程组发送 SIGSTOP 或 SIGCONT，停止使用 process.kill。已经发往外部的操作仍可能继续、超时或产生费用。
- 暂停期间仍占用 Session，时限继续累计。可以在暂停中取消，此时状态经 `cancelling` 到 `cancelled`。取消或超时不回滚已经发生的外部操作。
- Agent 的 `timeout_seconds` 可配置为 1 至 1800 秒。会话默认 600 秒。服务端可设置 `TEAM_RUN_TIMEOUT_SECONDS` 为 1 至 86400 的整数，取它与上述时限的较小值。从申请环境前开始计时，通过控制轮询检查，阻塞中的 ADX 请求会影响响应时间。
- 成功为 `done`，超时为 `timed_out`。进程异常或服务重启时，未能确认结果的记录为 `unknown`。仅成功的执行会更新会话检查点。继续操作要求当前执行线程仍然存在，不提供跨服务重启的进程恢复。
