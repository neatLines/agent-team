# ADX 编码与独立复测

1. 默认在本次任务的 `/work` 工作。需要改动已有文件时，在项目群或子任务中选择可写的[主工作目录](resources.md)。执行人与复核人可分别选择已配置的执行器，详见 [CLI 适配](native.md)。
2. 执行人在 ADX 环境内直接修改挂载目录，完成后平台在主目录执行指定的测试命令。非零退出码触发返工。
3. 复核人在另一个 ADX 环境里以只读方式挂载执行结果（默认路径为 `/delivery`，显式指定的项目目录沿用原路径），检查文件并出具结论。随后 Team 在此环境运行相同测试。测试必须能够在只读项目目录中执行，可将临时产物放在 `/tmp`。
4. 两次测试均通过且复核回复 `PASS` 后，任务进入待验收。详情记录环境 ID、命令、退出码及输出。已验收任务可下载正文和报告。

修改立即写入宿主机，包括测试命令产生的文件。其他进程也可能修改这些文件。请在执行和复核期间避免并发写入，验收前检查实际文件。版本管理由用户自行安排。

## 工具与限制

- 工具与模型调用由原生 CLI 管理。SDK 不提供额外的本机 MCP 工具。
- Team 调用 `Session::exec` 在已有 ADX 环境的主目录运行验收命令。使用会话的 HOME 以复用编译缓存。每次限时 300 秒，合并输出保留末尾 8000 字符。验收命令可访问授权凭据，仅使用可信命令。

## 接口与执行配置

Team 的 `POST /api/coding` 接收 room、title、details、owner、reviewer、memory、command 和可选的 resources、workspace。room 为项目群 ID，owner 与 reviewer 是不同的在职成员 ID，memory 是是否额外使用共享笔记的布尔值。返回任务编号并开始执行。结果通过 `GET /api/board` 的 tasks 查看，coding 中包含 command 和 attempts。

通过 Managed Agents SDK 的 `profile` 和 `configure` 读写执行配置。注册 Agent 后可设置 instructions、disabled、timeout_seconds、adapter 和 model。团队员工配置在执行前同步。SessionConfig.workspace 指定 cwd 和 mounts。任务命令和复核规则由 Team 保存。

执行器支持 pi、dsh、codex 和 mcode。参见[原生执行器](native.md)和[会话控制](jobs.md)。
