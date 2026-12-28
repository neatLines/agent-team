# 单机目录、凭据与技能

资源可以是目录、凭据或技能。Team 维护名称、路径和授权，按每次运行的员工和群解析挂载列表和工作目录。文件始终位于宿主机，同一个目录可以供多个会话使用。

## 自动挂载

新任务建新群。聊天窗口的加号可打开空白建群表单。一个群有一份共享目录，每位群成员各自拥有一个聊天 Session。

以下宿主路径相对于 `/srv/agent-team/resources/managed`，由 Team 管理，无需手动授权。

| 沙箱路径 | 宿主路径 | 范围 |
| --- | --- | --- |
| `/personal` | `employees/<员工 ID>` | 创建员工时生成，同一员工的私聊、各群共用，改名不变 |
| `/shared` | `groups/<群 ID>` | 建群时生成，群成员共享，私聊中没有此挂载 |
| `/work` | `sessions/<Session ID>` | 首次执行时生成，同一 Session 复用 |

这些目录在 ADX 暂停、重建或群归档时保留，执行 Team 的开发部署命令会清空。员工可以跨群访问个人目录，因此不要把需要在群之间隔离的资料放在那里。要与同事共享成果时写入 `/shared`。新群不继承旧群的目录授权，但可手动授权同一个外部目录。

## 原生配置目录

员工字段 `config_dir` 引用普通目录资源 ID。Team 单独将它挂载到 `/harness-config`，无需再次授予工作区权限。DSH 和 MiniMax Code 只读，Codex 可写以刷新凭据。SDK 单独从 `$TEAM_MOUNT_ROOT/native` 挂载当前原生上下文到 `/agent-state`。同一员工可以跨会话读取个人文件。见[原生配置](native.md)。

资源页统计直接分配和原生配置引用，同一员工只计一次。默认配置目录和员工正在使用的配置目录不会重复列入可选附加资源，已有的显式授权仍可查看和撤销。员工编辑页优先列出已分配资源，单独显示所属群的授权。

## 准备目录

本机部署要求 ADX standalone 的 `allowed_host_paths` 允许 `/srv/agent-team/resources`。Team 容器和 ADX 使用相同的宿主路径。Docker 部署使用以下两个目录。

- `/srv/agent-team/resources/managed` 下由 Team 按资源 ID 创建空目录。部署时会清空。
- `/srv/agent-team/resources/external` 保存用户管理的目录。部署会清空注册记录，原始文件保留。重新注册后分配权限即可使用。

Team 容器以只读方式挂载外部根目录，实际读写由 ADX 根据授权直接挂载宿主目录。Team 容器和 ADX 环境使用相同的 UID 和 GID（1000）。SDK 创建环境时设置 `processUser`，没有挂载目录时也使用同一身份。托管目录权限为 `0700`。外部目录须允许该用户访问，平台不会修改已有文件的权限。

```bash
root="${TEAM_HOME:-/srv/agent-team}/resources/external"
mkdir -m 700 "$root/demo"
```

Team 直接在宿主启动时，`TEAM_MOUNT_ROOT` 指定托管根目录，`TEAM_RESOURCE_ROOTS` 指定允许注册的外部根目录，多个绝对路径以冒号分隔。根目录末段用作别名，须唯一。确保 ADX 也允许这些路径。

### 验证非 root 访问

在沙箱中执行 `id`，检查进程是否以预期用户运行。确认该用户可以访问工作目录、读取只读挂载，并能在授权的读写目录创建文件。若遇到权限错误，检查宿主目录属主、上级目录的执行权限和 ADX 启动配置。

## 分配与撤销

1. 进入「资源 → 添加资源」，创建托管目录，或选择「注册外部目录」、根目录 `external`、相对路径 `demo`。留空会注册整个根目录。请选择实际存在的目录，避免符号链接、重复或相互包含的路径。
2. 在员工或群中分配「只读」或「读写」。员工授权跨群生效，群授权仅在对应群内生效，重复授权时只读优先。
3. 群可以将已授权的目录设为主工作目录。例如资源 5 挂载为 `/workspace/5`，未指定主目录时在 `/work` 执行。
4. 在相应对象上取消分配。移除一项授权后，其他来源的授权仍可能生效。解除注册前须移除员工和群关联。解除注册保留磁盘内容。

处理消息时 Team 比较挂载配置。相同配置复用环境，工作目录或授权改变时重新创建环境。变更不打断已开始的操作，也不会删除模型历史里已出现的内容。环境过期后，SDK 重新挂载原目录，同一执行器使用已确认的原生状态续接。沙箱临时文件随环境回收。

**写入直接生效。** 两个会话同时改同一文件可能相互覆盖。测试、复核失败或取消运行都不会回滚文件。需要隔离时请分配不同的目录。请只注册可信内容，避免包含密钥、Git 凭据和个人配置。

## 凭据

在「资源 → 添加资源 → 添加凭据」填入资源名称、环境变量名和非空凭据值。变量名仅允许大写英文字母、数字及下划线，不能以数字开头。员工和群可选择「使用」。同一会话不可同时分配两份变量名相同的凭据。凭据不能设为主工作目录。

例如 `GH_TOKEN` 存放于 `/srv/agent-team/resources/managed/<资源 ID>/value`，文件权限为 `0600`，内容未加密。授权后该目录在沙箱内只读挂载到 `/run/secrets/GH_TOKEN`。Shell 和测试命令的进程环境中提供 `GH_TOKEN`。可使用 `test -n "$GH_TOKEN"` 验证变量是否可用，无须打印其值。

授权后，沙箱进程可读取和复制原值。请仅运行可信程序，避免在提示、日志或工具参数中使用明文。撤销授权后，下一次运行会重新解析挂载。删除凭据会移除本机保存的值，已签发的令牌还需在签发方撤销。

## 技能

在「资源 → 添加资源 → 注册技能」中选择外部根目录并填写单个技能的相对路径，例如 `skills/code-review`。该目录的顶层须有普通文件 `SKILL.md`。建议让目录名和技能名一致。以下是最小示例。

```markdown
---
name: code-review
description: 用户要求审查代码变更时使用。
---

优先报告能复现的问题，标明位置并给出测试建议。
```

在员工或群中选择「使用」。ADX 只读挂载整个目录到 `/skills/code-review`，会话 HOME 的 `~/.agents/skills` 链接到 `/skills`。原生 CLI 决定如何发现和加载技能。Team 不在入职消息中插入技能路径或正文。技能不能作为主工作目录或执行器配置目录。同一会话中多个来源授权同一个技能时只挂载一次，不同技能目录需使用不同的末级目录名。

撤销所有来源的授权后，下次执行会更新挂载。已读入历史的内容仍可能保留。解除注册会保留外部源文件。

## 接口

- `GET /api/board` 返回 `roots` 和 `resources`。每项资源包含 `id`、`name`、`kind`、`source` 和沙箱路径 `target`。
- `POST /api/resources` 接受 `{"name":"设计资料","kind":"managed"}` 或 `{"name":"示例","kind":"directory","source":"external/demo"}`，返回整数 ID。
- 技能使用 `POST /api/resources`，例如 `{"name":"代码审查","kind":"skill","source":"external/skills/code-review"}`。授权使用 `{"id":9,"mode":"use"}`。
- 凭据使用 `POST /api/resources`，例如 `{"name":"代码托管","kind":"secret","source":"GH_TOKEN","value":"<短期令牌>"}`。授权使用 `{"id":8,"mode":"use"}`。资源列表不会返回 `value`。
- `DELETE /api/resources/{id}` 成功返回 204，仍有关联时返回 409。
- 员工和群使用 `"resources":[{"id":5,"mode":"shared"},{"id":7,"mode":"readonly"}]`。群还可指定 `"workspace":5`。

下面只列出额外挂载的示例。SDK 只接收通用的 `WorkspaceSpec` 配置，宿主路径用于 ADX 创建环境。执行器收到工作目录、沙箱路径和访问权限。

```json
{
  "cwd": "/workspace/5",
  "mounts": [
    {"source": "/srv/agent-team/resources/external/demo", "target": "/workspace/5", "readonly": false},
    {"source": "/srv/agent-team/resources/managed/7", "target": "/workspace/7", "readonly": true}
  ]
}
```
