# Managed Agents SDK 会话控制与 Team 接口

每个 Session 同时运行一个推理请求。应用用 `client.session` 创建或打开会话，也可以用 `client.get_session(id)` 取回会话。

- `session.plan()` 读取空闲会话的有效计划。`session.doctor().await` 额外检查宿主路径和 ADX 连接。详见 [SDK 诊断](../managed-agents-sdk/README.md#在执行前检查配置)。
- `session.result(request_id)` 读取原输入的终态结果，配置变更后仍然可查。成功结果包含可选用量和耗时。运行中返回 `Conflict`。
- `session.configure(&config)` 持久化工作区和指令。配置变化时需要会话空闲。
- `session.send_interactive(&message, listener)` 接收一个装箱的回调。仅在 `Interaction::Poll { can_steer: true }` 时返回待追加的文本，其他情况返回 `None`。`Accepted` 表示执行器确认接收，`Deferred` 表示应用可排队续聊。缺少回执时不可假设未送达。`Report` 携带已结束的阶段性可见文本。
- `session.send(&message)` 等待回复。`session.send_stream(&message)` 返回 Tokio 通道，推送最新文本、工具和状态快照，终态后关闭。丢弃接收端不会停止推理。
- `session.submit(&message)` 等待 SDK 持久化输入并返回回执。用 `session.status(request_id)` 检查处理状态。重复提交同一输入可取回相同回执，新的输入 ID 表示新的业务请求。
- `session.environment().exec(command)` 向已有的空闲环境发送命令。应用负责将命令和消息串行调度。
- `session.events()` 读取前 100 条持久事件。`session.events_after(Some(cursor))` 读取该事件后的下一页。`session.subscribe(Some(cursor))` 补读后持续跟随。事件 ID 可跨连接使用，不要求相邻。不要将活动快照当成全部历史。
- `session.pause(request_id)`、`session.resume(request_id)` 和 `session.interrupt(request_id)` 针对指定的在途输入，旧请求不会影响下一条。`session.close()` 在空闲时归档会话并释放环境，保留历史。
- `session.profile()` 查询本会话快照。`session.refresh_profile()` 在空闲时采用新定义。切换执行器前须显式放弃已有原生上下文。`session.reset_context()` 保留 SDK 记录及工作区，不重发之前的消息。

Team 通过 `GET /api/activity` 订阅 SSE。每次连接或重连先收到普通消息，内容是最近活动的完整数组，客户端据此替换缓存。后续 `patch` 事件的 `rows` 只包含新增或有变化的完整记录，以 `[session, request]` 为键。若附带 `order`，按该键列表排序并移除已离开窗口的记录。仅运行时长变化时不推送，浏览器本地计时，结束时使用服务端记录的耗时。

Team 通过 POST 调用 `/api/sessions/{id}/pause`、`/resume`、`/interrupt` 或 `/reset`，路径中的会话 ID 和 JSON 正文中的 `{"turn":42}` 共同定位输入。重置只接受最新一次需要恢复的失败消息，要求会话空闲。Team 不自动重发未完成的输入。

## 暂停、取消和超时

- 正常运行时为 `pending`。在此状态请求暂停，状态经 `pausing` 到 `paused`。待 `paused` 后请求继续，状态经 `resuming` 回到 `pending`。请求成功表示已收到请求，若同时结束，以最终查询为准。无效状态转换返回冲突错误。
- 暂停和继续操作通过 Execd 核对进程标识，再向 Linux 进程组发 SIGSTOP 或 SIGCONT。暂停期间仍占用会话，时限继续累计。暂停中的 CLI 会在处理取消时解冻。
- 停止先记录 `interrupt_requested`。已发出的 prompt 等待 ACP 的 `cancelled` 终态，轮询时检查 5 秒确认窗口。正常完成先到则保留答案。未获得终态时尝试回收进程并记录 `unknown`。输入发送前取消可以直接结束。`cancel_confirmed` 指示是否有原生取消确认。取消和超时均不会回滚外部操作。
- 默认不限制单次推理总时长。SDK 的 `RuntimeConfig.timeout_seconds` 与 `Profile.timeout_seconds` 均默认为 `None`。只配置一个时按指定值执行，同时设置时取较小值。Team 使用 `TEAM_RUN_TIMEOUT_SECONDS` 设置应用时限，留空或未设置表示不限时。Team 和 Profile 均接受 1 至 86400 的整数秒数。
- 显式时限从申请环境前开始计算，SDK 在控制轮询时检查，阻塞中的 ADX 请求会影响响应时间。仅显式限时时向 Execd 的 `process.start` 传递相应的进程运行秒数。单次 HTTP 请求超时、ADX 空闲暂停及执行器自身的工具时限保持独立。
- DSH 明确报告本轮因模型连接中断而结束时，SDK 返回 `failed` 和 `reason=model_transport`。Team 将投递标记为 `model_transport`，允许网络恢复后继续发送新消息。SDK 没有收到可信终态时仍记录 `unknown`。
- 成功为 `done`，取消为 `cancelled`，超时为 `timed_out`，准备失败或执行器明确报告截断、拒绝时为 `failed`，通过 `reason` 和 `stop_reason` 区分。未知结果为 `unknown`。收到可识别的原生终态后可更新检查点。标记缺失时需核对原生历史。继续操作要求当前执行线程仍然存在，不提供跨服务重启的进程恢复。
