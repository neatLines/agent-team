# 验收真实挂载与独立复测

先完成 [Team 部署](../team/README.md)，确保当前用户的 UID 和 GID 均为 1000。以下命令在外部目录下创建临时测试项目，最后一条测试应失败。

```bash
repo=$(mktemp -d "${TEAM_HOME:-/srv/agent-team}/resources/external/clamp.XXXXXX")
printf '%s\n' 'export function clamp(n,min,max){return Math.max(min,Math.max(n,max))}' > "$repo/range.mjs"
cat > "$repo/range.test.mjs" <<'JS'
import test from 'node:test'
import assert from 'node:assert/strict'
import {clamp} from './range.mjs'
test('within bounds',()=>assert.equal(clamp(5,1,10),5))
JS
chmod 600 "$repo/"*.mjs
basename "$repo"
(cd "$repo" && node --test)
```

1. 在「资源」注册外部目录。根目录选 `external`，相对路径填 `basename` 输出。创建两位员工并加入项目群，例如 Ian 和 Sam，将该目录授权为读写并选为主工作目录。
2. 在群聊输入「修复 clamp 在范围内的错误并补充上下边界回归测试，保留原测试」，点击「改代码」，选 Ian 执行、Sam 复核，测试命令使用 `node --test`。此操作会消耗真实模型额度。
3. 检查任务详情中的环境 ID 不同、命令一致、退出码均为零。验收前在宿主机检查原始断言和新增测试，运行 `(cd "$repo" && node --test)`。文件在人工验收前就应已更新。
4. 用同一员工在群中读取 `range.mjs`。随后在宿主执行 `printf '%s\n' 'fresh-value' > "$repo/probe.txt"`。等待 ADX 暂停后再次请该员工读取 `probe.txt`。核对输出、环境 ID 和复用事件。
5. 将群目录改为只读，确认员工没有其他写入渠道。再次发起对话，检查新环境和读取结果。确认该员工无法通过挂载修改原文件。

以上步骤验证单机真实目录访问。复核期间不要让其他任务写入该目录。
