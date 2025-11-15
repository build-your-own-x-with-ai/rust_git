## 目标
- 用纯 Rust 实现最小可用 Git 客户端：`init/add/write-tree/commit/status/log/branch/checkout/remote add/push`。
- 不使用任何 Git 专用库（如 libgit2/git2），仅依赖通用库（压缩、哈希、CLI、日志）。
- 远程推送走标准 Git Smart 协议（receive-pack），首选 SSH 子进程通道实现（与远程 `git-receive-pack` 交互），可选 HTTP 智能协议。

## 当前代码中需替换的依赖与位置
- 移除 `Cargo.toml` 中 `git2` 依赖：`Cargo.toml:9`
- 替换所有 `git2` 的使用：
  - 推送：`src/push.rs:2, 30–36`
  - 仓库操作：`src/repo.rs:3, 10, 18–21, 23–28, 32–58, 68–99, 101–128`

## 技术方案概述
- 对象存储（`.git/objects`）：
  - `blob/tree/commit` 对象编码：`"{type} {len}\0{payload}"`，SHA‑1（20字节）→ 40位 hex；zlib 压缩存储到 `objects/xx/yyyy...`。
  - 读写 API：`hash_object(path|bytes) -> oid`、`read_object(oid) -> (type, bytes)`。
- 树对象（write-tree）：
  - 目录树递归，条目格式：`{mode} {filename}\0{20-byte oid}`，`mode` 取 `100644/100755/40000`。
  - 从暂存区快照生成根 tree oid。
- 提交对象（commit）：
  - 文本格式：`tree <oid>\n[parent <oid>\n]*author <name> <email> <timestamp> <tz>\ncommitter ...\n\n<message>`。
  - 更新 `refs/heads/<branch>` 并维护 `HEAD`。
- refs 与 HEAD：
  - `HEAD` 支持符号引用（`ref: refs/heads/main`）与游离（直接 oid）。
  - 简易 `update-ref` 实现（原子写、回滚保护）。
- 暂存区（index，最小实现）：
  - 使用简易自定义文件（如 `.git/rgit-index`），记录：路径、文件模式、blob oid、mtime/size。
  - `add`：计算 blob；更新索引；忽略规则（最小化）。
- 状态与日志：
  - `status`：工作区 vs 索引 vs HEAD（比较哈希与存在性）。
  - `log`：按父链遍历提交对象输出。
- 远程交互（push）：
  - pkt-line 编码/解码：`<len(4 hex)>payload`；`0000` flush；支持 NUL capabilities。
  - `receive-pack`（v0）客户端：
    1. 与远端建立通道（SSH 子进程）并读取广告 refs 与 capabilities。
    2. 计算更新：`old new refs/heads/<branch>\0capabilities` 第一行，后续更多更新行。
    3. 发送 `0000`，随后直接发送原始 packfile 字节。
    4. 读取服务端状态响应（非零状态与错误信息）。
  - packfile 写入（version 2，无 delta，易实现）：
    - 头：`PACK` + 4字节版本 + 4字节对象数。
    - 对象条目：type+size 变长编码 + zlib 压缩后的对象数据。
    - 结尾：整个 pack 的 SHA‑1（20字节）。
  - 对象选择：从本地待推 tip（`refs/heads/<branch>`）可达图遍历，收集 `commit/tree/blob`，最小版不做`have`协商（可能重复传输，但可工作）。
- SSH 通道实现（推荐）：
  - 用 `std::process::Command` 启动：`ssh <host> "git-receive-pack <repo-path>"`。
  - 通过子进程 `stdin/stdout` 双向收发 pkt-line 与 packfile。
  - 认证沿用系统 `ssh-agent` 与私钥，无需引入 SSH 库。
- HTTP 智能协议（可选）：
  - `POST /<repo>/git-receive-pack`，`Content-Type: application/x-git-receive-pack-request`，Body：pkt-line 命令 + packfile；响应 `application/x-git-receive-pack-result`。
  - 依赖标准 HTTP 客户端库（非 Git 库）。

## 依赖选型（非 Git 库）
- `clap`（CLI）、`anyhow`（错误）、`tracing`（日志）
- `flate2`（zlib 压缩）、`sha1`（哈希）、`walkdir`（遍历）
- 可选：`time/chrono`（时间戳）、`reqwest`（HTTP，可选）

## 实施步骤
1. 移除 `git2` 并替换仓库层：
   - 纯文件系统实现 `.git` 结构与 `HEAD/refs`；完成 `init/branch/checkout/update-ref`。
2. 对象层与索引：
   - `hash-object`/`cat-file` 开发辅助；完成 `add`（生成 blob 并写索引）。
   - `write-tree`（递归构建）；`commit`（写提交对象并更新分支）。
3. `status/log`：
   - 基于对象与索引实现对比与遍历。
4. 远程协议模块：
   - `pktline.rs`（读写）、`pack.rs`（构建）、`remote.rs`（SSH 通道建立与管道处理）。
   - 实现 `push <remote> <branch>` 全流程，输出进度与错误。
5. 端到端测试：
   - 本地起一个裸仓库（作为远端）并配置 SSH 访问；验证 `init → add → commit → push`。
   - 校验远端 `refs/heads/<branch>` 与对象可读。

## 交互与用法
- `rgit init`、`rgit add <path>`、`rgit commit -m "msg"`、`rgit remote add origin ssh://...`、`rgit push origin main`
- SSH 私钥与代理沿用系统配置（`~/.ssh` 与 `ssh-agent`）。

## 风险与取舍
- 不做对象协商（have/ACK）将导致重复对象传输，影响性能但不影响正确性。
- 不实现 delta 压缩，pack 较大，但实现复杂度显著降低。
- 通过系统 `ssh` 子进程与远端 `git-receive-pack` 交互不引入 Git 库，同时保证协议兼容。

## 里程碑
- M1：对象/索引/提交/refs（本地功能完整）
- M2：pkt-line 与无 delta packfile（可打包）
- M3：SSH receive-pack 推送（最小版成功）
- M4：状态/日志完善与错误处理
- M5（可选）：HTTP 智能协议与对象协商增强