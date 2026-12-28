# Team

Team 是单机开发工作台。你可以创建长期员工，为每位员工选择执行器和原生登录目录，再按项目组群。一个员工能参加多个群，在每个群里保留独立的聊天会话。

**运行条件**　当前版本适合个人可信网络。工作台没有登录认证，聊天和自动化使用真实模型。首次使用请先确认服务的监听地址和凭据授权范围。

## 协作设计

### 长期员工按项目组群

同一个人可以在开发组负责实现，在另一个群里负责检视。员工保存长期身份、执行器和个人指南，群保存项目讨论、成员分工和共享资料。新任务可以重新组群，无需复制员工或清空此前的对话。

**聊天会话按群和员工的组合创建。** 如果一个员工只有一份上下文，两个项目的讨论就会混在一起。如果一个群只用一份原生会话，使用不同 CLI 的成员又无法分别保留自己的推理历史。

```text
开发组  ── Alex / Codex ── 会话 A ── 工作区 A ─┐
        └─ Bo   / DSH   ── 会话 B ── 工作区 B ─┴─ 开发组 /shared
检视组  ── Alex / Codex ── 会话 C ── 工作区 C ─── 检视组 /shared
```

Bo 在开发组补充测试结果后，Alex 下次在开发组发言时，Team 将新增的公开消息交给会话 A。会话 C 不会自动收到这段讨论。Alex 的 A 和 C 仍共用个人目录和员工级授权，所以项目专属文件应放在群目录，项目凭据应按群或任务授权。

### 什么时候需要负责人

日常讨论可以直接点名。需要多人分工时，群负责人在独立会话中拟定计划，Team 检查依赖、派发子任务，再把交付送回负责人的群聊会话汇总。负责人是群内角色，无需额外常驻一个管理进程。这种安排支持不同执行器跨会话协作，Team 能跟踪自己派发的任务，无法统一管理 CLI 内部创建的所有子智能体。详见[群内分工与交接](../docs/meeting.md)。

### 为什么按文件交接

群消息适合说明决定和进度，代码复核需要检查实际文件。编码任务为执行和复核分别创建会话，复核方只读挂载执行结果，在自己的环境里重新运行测试。这样可以检查同一份交付，无需每轮复制仓库。共享可写目录仍有并发覆盖风险，退回任务也不会撤销写入。详见[编码与独立复测](../docs/coding.md)。

## 从员工到一次回复

| 你在界面上的操作 | Team 负责 | [Managed Agents SDK](../managed-agents-sdk/README.md) 负责 |
| --- | --- | --- |
| 创建员工 | 保存员工资料、原生配置引用，创建个人目录 | 首次调用时按员工 ID 注册 Agent 和配置 Profile |
| 新建群并点名 | 确定成员角色、授权、群消息增量和检索资料 | 为该群的该成员打开 Session，按需申请 ADX 环境 |
| 继续对话 | 提交新消息和补充上下文 | 核对检查点，启动原生 CLI 续接，持久化结果 |
| 分派与复核 | 拆分任务，指定执行人与复核人，判断交付状态 | 分别运行执行会话和复核会话，在绑定环境中运行命令 |

## 单机准备

在 Linux 上准备 Rust 1.95、Node 24、Git、curl、Docker、kubectl、Helm 和可访问的 ADX Core。以下命令在仓库根目录执行。

```sh
npm ci --prefix managed-agents-sdk/harness --ignore-scripts --no-audit
cargo build --locked --workspace --bins --examples
./scripts/build-common.sh
docker build --network none -t agent-team-pi:session managed-agents-sdk/harness
```

公共镜像使用构建机上的 kubectl、Helm 和 Debian 软件源，详见[工具清单与离线检查](../docs/native.md#公共工具镜像)。将镜像发布到 ADX 节点可拉取的仓库。按需构建 [Codex、DSH 和 MiniMax Code 镜像](../docs/native.md)。首次部署时复制[通用配置模板](../.env.example)，填写 ADX 连接信息、镜像地址和配置目录。脚本读取的文件使用 Bash 语法，只加载可信文件。

```bash
mkdir -p "$HOME/.config/agent-team"
(umask 077; cp -n .env.example "$HOME/.config/agent-team/adx.env")
chmod 600 "$HOME/.config/agent-team/adx.env"
```

`TEAM_HOME` 指定部署根目录，默认 `/srv/agent-team`。使用独立的绝对路径，不含符号链接或末尾斜杠。下文的宿主路径以默认值为例，使用其他路径时同步修改 ADX 挂载白名单。模型密钥和订阅登录文件保存在各执行器的原生配置目录。

按[原生配置目录](../docs/native.md)准备文件。启动前确保 ADX 可以挂载 `/srv/agent-team/resources`，当前用户可以写入 `/srv/agent-team/resources/managed`，外部目录放在 `/srv/agent-team/resources/external`。仅在本机使用时，构建完二进制并发布镜像后运行以下命令。

```bash
./scripts/local-web.sh
```

启动后访问[本机工作台](http://127.0.0.1:8787)。可用 ADX_ENV_FILE 替换配置路径。

员工默认使用 Pi Coding Agent。Team 根据镜像显示执行器，按配置目录使用原生账号。创建或编辑员工时可以指定模型 ID，留空沿用原生默认值。默认空闲 180 秒后暂停，暂停保留 86400 秒。SDK 在状态目录下的 `.agent-env/` 保存环境绑定。员工个人目录中的原生会话文件可在环境重建后继续使用。

### 开发会话资源

Team 默认每个会话申请 `TEAM_CPU_MILLIS=4000` 和 `TEAM_MEMORY_MIB=6144`，即 4 核、6 GiB。可在部署配置文件中调整，重新启动并加载配置后，下一次使用旧会话时 SDK 会按新规格重建环境。Docker 需要重新创建容器才能传入新的配置，注意下方开发部署脚本的数据清理行为。

按同时活跃的环境数规划容量。同一员工在不同群、执行和复核中可以占用多个环境。四个上述规格的环境共申请 16 核、24 GiB，实际能否同时启动取决于 ADX 可调度资源。日常 Rust 构建建议先运行受影响包的测试，详见[工具与缓存](../docs/native.md#公共工具镜像)。

### 用 Docker 运行 Team

确认本机 ADX 允许挂载 `/srv/agent-team/resources` 下的目录。确保 Linux 上的 Tailscale 已连接。部署用户的 UID 和主 GID 均须为 1000，并有权写入 `/srv/agent-team/team` 和 `/srv/agent-team/resources`。脚本使用前面构建的 `target/debug/team` 和基础镜像 `rust:1.95-bookworm`。如需指定其他二进制，可在构建时设置 `TEAM_BIN`。

**每次执行 `deploy` 都会清空 Team 数据。** 等待运行中的任务结束再部署。脚本会停止旧容器并释放已登记的 ADX 环境，再清理状态和托管文件。`build` 只构建镜像，日常重启容器可用 `docker restart agent-team-web`。

```bash
./scripts/docker-web.sh build
./scripts/docker-web.sh deploy
docker logs agent-team-web
```

脚本从宿主机 Tailscale 读取 IPv4 和域名，通过 `TEAM_TAILSCALE_IP` 和 `TEAM_TAILSCALE_DNS` 传入容器。容器使用 host 网络，监听回环和该 IPv4，端口由 `TEAM_WEB_PORT` 指定，默认 8787。仅限个人可信网络，任何能访问端口的人都能使用工作台。容器使用 UID/GID 1000，根文件系统只读，不挂载 Docker 或 Tailscale 套接字。

Docker 部署采用以下目录。

| 宿主路径 | 用途 | 重新部署 |
| --- | --- | --- |
| `/srv/agent-team/team/state` | Team 业务及会话数据库、会话绑定 | 清空 |
| `/srv/agent-team/resources/managed` | Team 托管目录和凭据 | 清空 |
| `/srv/agent-team/resources/external` | 用户注册的外部目录 | 文件保留，需重新注册 |

脚本读取 `adx.env`。Team 只保存原生配置目录的资源 ID。启动时自动注册配置中指定的目录，自动记忆提炼使用默认 Pi 配置。新工作台不会预建员工。

### 单机资源

新任务从「新建任务群」开始。员工自动挂载个人目录 `/personal`，同群成员共享 `/shared`，每个 Session 有独立的 `/work`。默认在 `/work` 工作。

从「资源 → 添加资源」创建托管目录，或选择 `external` 注册本机目录。员工、群和任务可以分别授权只读或读写。群或任务还可以指定主工作目录。员工直接访问 `/workspace/<id>`，授予读写权限后可修改原文件。多个会话可同时使用同一目录。见[目录准备、权限与生命周期](../docs/resources.md)。

聊天和改代码都使用所选 CLI 的原生工具。员工设置中选择执行器、模型和原生配置目录。通过资源授权控制哪些目录可访问、可写，以及哪些凭据和技能可用。

### 分配技能

将单个技能目录放在 `/srv/agent-team/resources/external/skills/` 下，例如 `code-review/SKILL.md`。在「资源 → 添加资源 → 注册技能」选择 `external`，填写 `skills/code-review`。随后在员工、群或任务的附加资源中选择「使用」。见[技能格式与挂载](../docs/resources.md#技能)。

### 为员工提供凭据

在「资源 → 添加资源 → 添加凭据」填写名称、变量名（如 `GH_TOKEN`）和凭据值。在员工、群或子任务中选「使用」。获得授权的沙箱可读取 `/run/secrets/GH_TOKEN/value`，Shell 和测试命令可以使用同名环境变量。

**仅授权给可信的员工和代码。** 凭据以明文文件保存在本机，工作台不回显保存的值。任何能使用工作台的人都可能通过沙箱访问凭据。请使用最小权限的短期令牌，避免把原值写入消息、测试命令或日志。原生配置目录中的模型密钥也可被获授权的沙箱程序读取。

### 从聊天开始协作

1. 从「员工」创建长期员工，设置姓名、职位、个人工作指南和私聊笔记。新工作台的通讯录为空，首次使用时点击「创建员工」。姓名不含空白或 @。改名保留身份和私聊历史。
2. 从「消息」私聊或组建项目群，指定负责人和各人的角色。普通群消息由负责人回复，也可用 `@Ray ` 点名。勾选「负责人分工」时，由负责人生成计划，[平台按依赖安排 1 至 4 名群成员并行协作](../docs/meeting.md)，产出进入任务看板，负责人汇总。每个群同时处理一条消息。
3. 用「派子任务」或回复下方的「转为子任务」在当前会话内派工。默认单人执行，可另选一位复核者。会话信息面板和任务看板均可查看进展。任务需手动开始，复核只接受去除首尾空白后的 PASS。用户可验收或填写意见退回。每轮任务使用新的执行会话和可选的复核会话，返工携带上次结果和意见。
4. 每个群的每位成员独享一个 Session。Team 只补发此成员上一次成功回复以来的其他群消息。新加入的成员可收到加入前的群历史。SDK 用原生会话 ID 续接。标题栏的加号打开空白建群表单。新群自行选择成员和资源，群目录、消息、自动记忆和规则独立。员工个人目录和员工级授权随本人跨群使用。
5. 员工、群和任务可通过资源分配技能。聊天支持单个纯文本附件（含文件名最多 12000 字）和实时回复。「运行」显示最近 100 条运行中的 Team 记录，含耗时、模型、用量和输出，可停止单次推理。停止不能撤回已提交给模型的请求，协作中其他步骤可能继续。
6. 在已验收任务的详情中可下载正文和完整报告。[自动化](../docs/automation.md)支持记录、提炼与召回会话记忆、定时发送和验收触发。

创建员工和项目群时，Team 分别在 `/personal/AGENTS.md` 和 `/shared/AGENTS.md` 创建可编辑的默认指南。员工资料和群设置可以编辑或恢复默认，保存后写入原目录。编辑器重新打开时读取磁盘版本，若编辑期间文件已被修改，保存冲突时应重新打开。Agent 也能直接修改可写目录中的指南，已打开的会话需再次读取才能看到变化。

新建原生会话时，Team 将员工身份、群信息、目录和指南路径作为首条用户消息的前缀。指南正文由执行器按需读取。续聊只传本次消息、群聊增量和检索资料。已建立会话的入职信息不会随资料修改自动重发。

员工私聊笔记仅用于该员工的私聊和关联任务。群协作规范由项目指南维护。手填笔记最多 2000 字。任务可选择团队共享笔记，默认不勾选。Team 使用 team.db 和 sessions.db。修改笔记不会抹去已保存的请求、回复或摘要。

聊天、委派、记忆提炼、汇报、执行和复核会调用真实模型，可能产生费用。自动化在 Team 服务运行期间生效。

- 仅供可信单用户环境使用，无登录认证。请勿在对话或记忆中填入凭据。服务中断时进行中的任务会在 Team 重启后标记异常。重试前先核对外部执行情况，重试会创建新一轮。

### 在项目群中交付代码

1. 组建至少两名可用员工的项目群。新项目可直接使用执行会话工作区。修改已有项目时，将项目目录以读写权限分配给群或子任务，并设为主工作目录。项目所需依赖需在镜像或挂载目录内可用。
2. 在群聊中填写需求，点击「改代码」，指定执行者、独立复核人和测试命令。默认 `node --test`。测试在两个环境中分别执行，复核时以只读方式挂载。
3. 在任务详情查看测试结果和复核报告。文件修改当即生效，测试失败或人工退回不会撤销改动。请在验收前核对实际文件，避免并发修改同一项目。

参见 [编码工具与权限](../docs/coding.md)、[异步执行与控制](../docs/jobs.md)、[复现验收](../docs/check-delivery.md)。

### 在个人 Tailscale 网络访问

Docker 部署已开启 Tailscale。宿主直接运行时，确认本机 Tailscale 已连接，然后运行 `./scripts/local-web.sh --tailscale`。Team 保留回环监听，并从 `tailscale status --json` 获取本机 Tailscale IPv4，在该地址的 8787 端口额外提供看板和 Team API。用启动日志打印的地址打开。启用 MagicDNS 时也可使用设备名或完整域名加端口。地址变更后需重启。未指定该参数时仅监听回环。

能访问该端口的设备都能查看私聊、群聊和笔记，修改任务并使用模型额度。请将 Tailscale 访问范围限定到可信设备。

## 状态与排查

宿主机直启默认使用当前工作目录，设置 `TEAM_STATE_DIR` 可指定已存在的状态目录。Docker 部署在容器中使用 `/state`。同一个会话库只允许一个服务进程打开。

| 现象 | 优先检查 |
| --- | --- |
| 执行器列表缺少选项 | 对应的 `TEAM_*_IMAGE` 是否传入 Team 进程，改动后需重新启动 |
| 已选执行器但首轮失败 | 镜像能否由 ADX 拉取，原生配置目录是否已注册，沙箱账户能否读配置文件 |
| 群里可用的资源在私聊不可见 | 核对资源来自群授权还是员工授权 |
| 重启后上轮显示 unknown | 核对实际文件和外部操作结果，再决定是否重试，SDK 不会自动重发 |

开发入口见 [Web 与业务路由](src/board.rs)、[群聊](src/board/chat.rs)、[授权与挂载](src/board/bindings.rs)、[代码交付](src/board/delivery.rs) 和 [前端](web/)。验证命令见[仓库首页](../README.md#开发检查)。

## 可选的 SeaweedFS

Team 的单机目录挂载不依赖对象存储。若需要单独运行 SeaweedFS，执行以下命令。S3 监听 `127.0.0.1:19000`，数据保存在 Docker 命名卷中。Team 不自动备份文件到此服务。

```bash
set -eu
work=$(mktemp -d)
node scripts/local-config.mjs
mkdir "$work/storage"
curl -fL https://github.com/seaweedfs/seaweedfs/releases/download/4.59/linux_amd64.tar.gz -o "$work/weed.tgz"
echo "6d4d63ecde9772b34aea4a23d159179dab050ad5d0163d2718d619c88728d8ab  $work/weed.tgz" | sha256sum -c -
tar -xzf "$work/weed.tgz" -C "$work/storage" weed
docker build -f deploy/SeaweedFS.Dockerfile -t agent-team-seaweed:4.59 "$work/storage"
docker compose -f deploy/compose.yml up -d storage
```
