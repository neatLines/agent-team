# ADX 中的 ACP 执行器

每条消息由 SDK 通过 ADX Execd 的 HTTP 接口启动一个 ACP stdio 进程。Codex 使用 codex-acp，DSH 使用 dsh --profile acp，MiniMax Code 使用 mcode acp。SDK 通过 process.send_stdin 发送 JSON-RPC，通过 file.read_chunk 分块读取进程重定向的输出。process.poll 在执行期间计入 ADX 活动。完成后关闭标准输入、清理进程和临时文件，空闲环境仍可自动暂停。

新建原生会话时，Team 将员工身份、群信息、目录和指南路径作为首条用户消息的前缀。指南正文由执行器按需读取。续聊只投递当前收件人的消息，不附带群聊历史。指令未变时不会重复发送。入职信息或目录说明有变化时，下一条主消息带上更新后的指令。

SDK 调用 initialize 协商能力，再使用 session/new 或 session/resume。没有 resume 时尝试 session/load。调用 session/prompt 期间通过 session/update 接收可见文本和工具事件，忽略思考内容。用量取决于执行器返回的 usage。每个会话同时只运行一个 session/prompt。运行中追加指令使用 Codex 声明的 _session/steering 或 MiniMax Code 的 mcode/session/steer。DSH 由应用排队续聊。

员工的模型 ID 留空时沿用原生设置。有指定值时核对会话的 model 配置，必要时通过 session/set_config_option 或 session/set_model 切换。DSH 启动时从挂载配置的 agent-default-model 派生 acp 插件设置。执行器在沙箱内按原有工具权限运行，ACP 请求单次许可时选择 allow_once，没有该选项时取消。

## 适配器能力

执行器由 [SDK 适配器注册表](../managed-agents-sdk/src/acp/adapters.rs) 声明，Team 从中筛选已配置镜像的执行器，并在工作台数据的 `capabilities` 中按执行器 ID 返回静态能力。具体进程的协商结果写入 SDK 的 `capabilities` 事件。应用必须依据本次轮询和回执决定追加消息是否送达。

## 配置目录

每名员工选择一个已登记的目录资源。Team 传递普通 ADX 挂载，沙箱内统一路径为 `/harness-config`。SDK 在沙箱内建立文件链接或传入原生配置路径。请使用专用目录，目录权限建议 0700，含凭据的文件建议 0600。授权的 CLI 和工具都能读取其中的凭据。

资源页显示的 `/workspace/<ID>` 是目录按普通资源授权时的路径。员工表单选择「原生配置目录」会使用专用挂载 `/harness-config`。例如 Codex 的 `$CODEX_HOME/auth.json` 链接到 `/harness-config/auth.json`。无需把登录目录另行分配给群。

| 执行器 | 宿主目录示例 | 文件与权限 |
| --- | --- | --- |
| DSH | `/srv/agent-team/resources/external/dsh` | 只读。使用 `cordis.patch.yml` 和 `.credentials.yaml`。自定义服务商配置需加载本地凭据插件。 |
| Codex | `/srv/agent-team/resources/external/codex` | 读写。用专用 `auth.json` 和可选的 `config.toml`。不要共享整个个人 CODEX_HOME。 |
| MiniMax Code | `/srv/agent-team/resources/external/mcode` | 只读。通过 `--config` 读取 `config.yaml`，会话数据留在各自的 HOME。 |

DSH 的 `cordis.patch.yml` 示例

```yaml
- insert:
    - id: credentials-local
      name: "@deepseek-ai/dsh-credentials-local"
      config: {path: /harness-config/.credentials.yaml, watch: false}
- id: llm-pi-ai
  config:
    providers:
      example:
        apiKeyEnv: MODEL_KEY
        api: openai-completions
        baseURL: https://example.com/v1
        models: [{id: example-model, name: Example}]
- id: agent-default-model
  config: {provider: example, model: example-model}
- id: session-title-llm
  disabled: true
```

`.credentials.yaml`

```yaml
version: 1
refs:
  MODEL_KEY: REPLACE_ME
```

Team 启动时登记 TEAM_CODEX_CONFIG、TEAM_DSH_CONFIG 和 TEAM_MCODE_CONFIG 指向的目录，取值格式为 `external/子目录名`。

Codex 需单独完成订阅登录。使用文件存储时，可在宿主执行以下命令。多个员工可以共用同一份登录，原生会话由 SDK 分目录保存。共用登录时凭据刷新会影响所有使用者，Team 不协调并发刷新。

```bash
dir="${TEAM_HOME:-/srv/agent-team}/resources/external/codex"
mkdir -p -m 700 "$dir"
CODEX_HOME="$dir" codex login --device-auth
```

完成登录后确认目录中已有 auth.json，再配置 TEAM_CODEX_IMAGE 和 TEAM_CODEX_CONFIG。仅挂载所需配置文件所在的专用目录。Codex 0.180.0 镜像需同时安装同版本的 `codex-code-mode-host`，否则推理可以成功，但工具调用会失败。

## 状态与恢复

Team 将 `$TEAM_MOUNT_ROOT/native` 配置为 SDK 的原生状态根。每个会话的当前上下文挂载到 `/agent-state`，CLI 使用 `/agent-state/home` 作为 HOME。旧 HOME 和 SDK 确认标记在挂载范围外。正常回复和已确认的取消均可产生检查点。目录丢失、检查点未确认或更换执行器时，Team 提示核对或显式新建上下文。执行开发部署会清空该状态根。

## 公共工具镜像

三种执行器都从 `agent-team-common:session` 构建。先在 Linux 构建机上安装与目标架构匹配的 kubectl 和 Helm，执行 `./scripts/build-common.sh`。脚本只把这两个可执行文件和 [Dockerfile](../deploy/Common.Dockerfile) 放进临时构建目录。构建需要访问 Debian 软件源，结束后会在断网容器内运行[工具检查](../scripts/check-tools.sh)。

| 任务 | 沙箱内可用的工具 |
| --- | --- |
| 获取代码和文件 | Git、SSH、SCP、rsync、curl、wget |
| 排查问题和编写脚本 | jq、ripgrep、Python 3、venv、PyYAML、Node.js、npm、Make |
| 处理[聊天附件](../team/README.md#上传附件) | openpyxl 读写 XLSX、python-docx 读写 DOCX、pdftotext 提取 PDF 文字 |
| 操作已授权的测试环境 | kubectl、Helm |

镜像不包含 kubeconfig。若通过技能挂载测试环境，命令应引用 `/skills/<目录名>/kubeconfig.yaml`，并显式指定测试上下文和命名空间。可先执行 `kubectl --kubeconfig <文件路径> config get-contexts` 离线核对配置。此检查不验证集群连通性或实际权限。

Linux x86_64 公共镜像提供 Rust 1.95.0、rustfmt、Clippy、GCC、G++、CMake、pkg-config、OpenSSL 开发库和 protoc。镜像使用固定工具链，不会根据仓库文件自动切换 Rust 版本。默认构建使用官方 Rust 镜像，安装组件需要访问 Rust 分发服务。镜像内不运行 Docker 守护进程。

直接使用 `cargo build` 或 `cargo test` 时，入口脚本默认设置 `CARGO_BUILD_JOBS=3` 和 `CARGO_TARGET_DIR=$HOME/.cache/cargo-target`。环境变量或命令行可以覆盖默认值，项目 Makefile 也可能自行指定并行度和输出路径。首次解析依赖时需要访问对应软件源。相同原生会话复用 HOME 内的缓存，新会话有独立目录。缓存占用持久化空间，不随 ADX 空闲暂停清理。

更新公共镜像后，重新构建执行器镜像，以新标签发布，再更新 Team 的镜像配置。

## 构建镜像

以下命令在仓库根目录执行，适用于 Linux x86_64、Node 24 和 npm 全局安装的 Codex CLI 0.180.0、@deepseek-ai/dsh 0.3.0-rc.4。两个 CLI 从同一个通用运行镜像构建，各自包含对应的 CLI。使用独立目录作为 Docker 构建上下文，只复制程序和依赖。

```bash
set -eu
ctx=$(mktemp -d)
codex_root=$(dirname "$(dirname "$(readlink -f "$(command -v codex)")")")
dsh_root=$(dirname "$(dirname "$(readlink -f "$(command -v dsh)")")")
vendor="$codex_root/node_modules/@openai/codex-linux-x64/vendor/x86_64-unknown-linux-musl"
cp "$vendor/bin/codex" "$vendor/bin/codex-code-mode-host" "$vendor/codex-path/rg" "$ctx/"
./scripts/build-common.sh
mkdir "$ctx/dsh"
tar -C "$dsh_root" --exclude='*.map' --exclude='*.ts' --exclude='*.tsx' \
  --exclude='*/docs' --exclude='*/@deepseek-ai/dsh-client-ui-*' \
  --exclude='*/@deepseek-ai/libreoffice*' --exclude='*/node-pty/prebuilds' \
  -cf - lib package.json node_modules | tar -xf - -C "$ctx/dsh"
for adapter in codex dsh; do
  docker build -f deploy/Native.Dockerfile --target "$adapter" \
    -t "agent-team-$adapter:session" "$ctx"
done
npm ci --prefix deploy/codex-acp --omit=optional --ignore-scripts --no-audit
docker build --network none -t agent-team-codex:acp deploy/codex-acp
```

发布 `agent-team-codex:acp` 和 `agent-team-dsh:session` 到 ADX 可访问的仓库，对应设置 `TEAM_CODEX_IMAGE` 和 `TEAM_DSH_IMAGE`。Codex ACP 适配器固定版本 2.18.0，使用镜像内已有的 Codex 可执行文件。

## 验证

运行 `cargo test --locked --workspace --all-targets` 检查消息和会话契约。部署后让员工读写挂载文件，等待 ADX 自动暂停，再追问第一轮的随机短语并核对环境 ID 和续接事件。

## MiniMax Code

在仓库根目录使用 Node 24 和 npm 安装[官方 CLI](https://github.com/MiniMax-AI/minimax-code)。构建机和镜像需使用相同的 Linux 架构、libc 和 Node ABI。以下命令使用已有的通用镜像。

```bash
ctx=$(mktemp -d)
printf '%s\n' '{"private":true,"allowScripts":{"@minimax-ai/code":true,"better-sqlite3":true}}' > "$ctx/package.json"
(cd "$ctx" && npm install --save-exact --include=optional @minimax-ai/code@0.9.2)
docker build --network none -f deploy/MCode.Dockerfile -t "$TEAM_MCODE_IMAGE" "$ctx"
docker push "$TEAM_MCODE_IMAGE"
```

将 `TEAM_MCODE_CONFIG` 设为 `external/mcode`，在对应目录创建原生配置 `config.yaml`。参考[配置模板](../deploy/examples/mcode.config.example.yaml)，将服务地址、密钥、模型 ID 和推理参数替换为服务商实际支持的值。只在仓库外的配置目录保存真实凭据。

在员工表单选择 MiniMax Code，模型 ID 可填 `custom_provider:example/example-model` 或留空。SDK 在 ADX 内运行 `mcode acp --config /harness-config/config.yaml`。

可选将 [MiniMax 主动汇报示例](../deploy/examples/mcode.append-system-prompt.md) 保存到 MiniMax 配置目录的 `append-system-prompt.md`。文件存在时，适配器启动 `mcode acp` 时附加 `--append-system-prompt-file /harness-config/append-system-prompt.md`。MiniMax Code 自己加载并执行这些沟通要求，共用配置目录的会话在下次启动进程时生效。删除该文件即可恢复默认提示词。

## DSH 用量

DSH 的 ACP 适配在沙箱内通过 Cordis 插件转发当前会话的 `assistant/message` 用量数字。一次请求的输入是各步未缓存输入、缓存读取与缓存写入之和，输出是各步输出之和。上下文占用量不计入。若原生 ACP 结束消息直接提供用量，优先使用该值。统计只覆盖当前会话，独立子会话不合并。
