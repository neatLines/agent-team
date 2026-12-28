# ADX 中的原生 CLI

每次收到消息，SDK 通过 ADX Execd 在会话环境内启动所选 CLI。Pi 使用 `pi --print --mode json` 和 `--session`，DSH 使用 `headless --json` 和 `--session-id`。工作目录见[资源挂载](resources.md)。

新建原生会话时，Team 将员工身份、群信息、目录和指南路径作为首条用户消息的前缀。指南正文由执行器按需读取。续聊只传本次消息、群聊增量和检索资料。已建立会话的入职信息不会随资料修改自动重发。

原生 CLI 决定系统提示、工具、上下文压缩和模型路由。SDK 解析 CLI 输出，完整回复一次返回。Pi、DSH 和 MiniMax Code 的用量取自原生事件。

创建或编辑员工时填写「模型 ID」。留空沿用 CLI 的原生选择，切换执行器时清空此项。指定值从下一条消息起传给 CLI，已有会话仍请求原生续接。Pi、Codex 和 MiniMax Code 使用 `--model`。DSH 使用沙箱内自带的 Node 和 yaml 解析原生配置中的 `agent-default-model` 条目，在会话 HOME 生成只覆盖该条目的 `model.yml`，通过第二个 `--patch` 加载。共享配置目录保持不变。仅填写已配置的模型 ID。CLI 未上报模型名时运行页优先展示配置值，再回退到执行器名称。

## 配置目录

每名员工选择一个已登记的目录资源。Team 传递普通 ADX 挂载，沙箱内统一路径为 `/harness-config`。SDK 在沙箱内建立文件链接或传入原生配置路径。请使用专用目录，目录权限建议 0700，含凭据的文件建议 0600。授权的 CLI 和工具都能读取其中的凭据。

资源页显示的 `/workspace/<ID>` 是目录按普通资源授权时的路径。员工表单选择「原生配置目录」会使用专用挂载 `/harness-config`。例如 Codex 的 `$CODEX_HOME/auth.json` 链接到 `/harness-config/auth.json`。无需把登录目录另行分配给群。

| 执行器 | 宿主目录示例 | 文件与权限 |
| --- | --- | --- |
| Pi | `/srv/agent-team/resources/external/pi` | 只读。使用 `models.json` 和 `settings.json`。只读挂载时可在 models.json 中配置 apiKey，避免在 auth.json 旁写入锁文件。 |
| DSH | `/srv/agent-team/resources/external/dsh` | 只读。使用 `cordis.patch.yml` 和 `.credentials.yaml`。headless 配置需加载本地凭据插件。 |
| Codex | `/srv/agent-team/resources/external/codex` | 读写。用专用 `auth.json` 和可选的 `config.toml`。不要共享整个个人 CODEX_HOME。 |
| MiniMax Code | `/srv/agent-team/resources/external/mcode` | 只读。通过 `--config` 读取 `config.yaml`，会话数据留在各自的 HOME。 |

以下是 Pi 原生配置的最小示例。替换服务地址、模型 ID 和密钥。只在宿主配置目录中保存实际值。

`models.json`

```json
{"providers":{"example":{"baseUrl":"https://example.com/v1","api":"openai-completions","apiKey":"REPLACE_ME","models":[{"id":"example-model","name":"Example"}]}}}
```

`settings.json`

```json
{"defaultProvider":"example","defaultModel":"example-model"}
```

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

两个目录可以使用同一个密钥，轮换时各自更新。已有员工的配置目录可在员工表单中更改。自动提炼使用 `TEAM_PI_CONFIG`。开发部署会自动登记 `TEAM_PI_CONFIG`、`TEAM_DSH_CONFIG`、`TEAM_CODEX_CONFIG` 和 `TEAM_MCODE_CONFIG` 指向的外部目录，取值格式为 `external/子目录名`。

Codex 需单独完成订阅登录。使用文件存储时，可在宿主执行以下命令。多个员工可以共用同一份登录，原生会话仍保存在各自的个人目录。共用登录时凭据刷新会影响所有使用者，Team 不协调并发刷新。

```bash
dir="${TEAM_HOME:-/srv/agent-team}/resources/external/codex"
mkdir -p -m 700 "$dir"
CODEX_HOME="$dir" codex login --device-auth
```

完成登录后确认目录中已有 auth.json，再配置 TEAM_CODEX_IMAGE 和 TEAM_CODEX_CONFIG。仅挂载所需配置文件所在的专用目录。Codex 0.180.0 镜像需同时安装同版本的 `codex-code-mode-host`，否则推理可以成功，但工具调用会失败。

## 状态与恢复

每个原生会话在 `/personal/.agents/<执行器>/team-cli-<UUID>` 保存独立 HOME。SDK 记录原生 ID、目录名、提交标识和群消息去重信息。重建 ADX 环境后，同一执行器可从这些文件恢复已提交的会话。目录被删除、提交标识失效或切换执行器时会创建新会话。未挂载可写个人目录的独立调用使用临时 HOME。执行开发部署会清空员工个人目录。

## 公共工具镜像

四种执行器都从 `agent-team-common:session` 构建。先在 Linux 构建机上安装与目标架构匹配的 kubectl 和 Helm，执行 `./scripts/build-common.sh`。脚本只把这两个可执行文件和 [Dockerfile](../deploy/Common.Dockerfile) 放进临时构建目录。构建需要访问 Debian 软件源，结束后会在断网容器内运行[工具检查](../scripts/check-tools.sh)。

| 任务 | 沙箱内可用的工具 |
| --- | --- |
| 获取代码和文件 | Git、SSH、SCP、rsync、curl、wget |
| 排查问题和编写脚本 | jq、ripgrep、Python 3、venv、PyYAML、Node.js、npm、Make |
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
```

将镜像发布到 ADX 工作节点可访问的仓库，并在启动 Team 的环境中分别设置 `TEAM_CODEX_IMAGE` 和 `TEAM_DSH_IMAGE` 为发布后的镜像地址。缺少对应镜像时，Team 不会提供该选项。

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

在员工表单选择 MiniMax Code，模型 ID 可填 `custom_provider:example/example-model` 或留空使用默认值。SDK 在 ADX 内运行 `mcode exec --permission full --input - --output-format stream-json`，通过 `--session` 续接。CLI 可直接操作沙箱内可写目录。用量取自 `turn.completed`，最终文本取自 `exec.completed`。
