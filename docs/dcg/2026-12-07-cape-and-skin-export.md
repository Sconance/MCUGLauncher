# 披风读取与皮肤导出

日期为 2026-12-07。桌面内核方法表已与 `@mcugl/frontpack-sdk@0.1.1` 的 72 项同序。

## 已接通的桌面端功能

- `read_cape(accountId?, refresh?)` 按指定 ID 或当前选择查找账号。未知账号和未选择账号返回 `NOT_FOUND`，离线账号返回 `null`。微软账号复用现有凭据流程读取 Minecraft Java 档案，从 `capes` 选取 `ACTIVE` 的有效 HTTP(S) 图片地址。档案无启用披风时返回 `null`，网络失败返回可重试的 `NETWORK_ERROR`。
- 普通读取优先使用归属当前账号的 `BackendState.cape`，再查按账号保存的进程内结果（含无披风结果）及有效的 Mojang 头像披风缓存。`refresh: true` 绕过这些缓存。锁内提取账号和修订快照，锁外访问凭据与网络，锁内复核后写回。切换账号同步当前披风，删除或重新登录会清除对应的档案查询结果。
- `export_skin(path, dataUrl)` 在后台线程校验并完整解码静态 PNG。支持 `data:image/png;base64,...`，解码大小最多 2 MiB，宽度为 64 到 1024 间的 64 的整数倍，高度为宽度或其一半。
- 导出要求已有父目录及大小写不敏感的 `.png` 扩展名。校验文件名、解析实际父目录并检查启动器数据目录和平台受保护系统目录。目标必须是新文件或现有普通文件。目录、链接和特殊文件会被拒绝。通过同目录临时文件原子替换，成功返回「皮肤已导出。」。
- `generate_handler!` 与 `METHODS` 都包含两条命令，方法表局部顺序为 `read_avatar → read_cape → export_skin → start_login`。官方前端封装为 `readCape(accountId?, refresh?)` 和 `exportSkin(path, dataUrl)`。演示读取返回 `null`，导出返回模拟保存提示。
- 工作区已有重复实现及冲突标记。保留本分支统一账号存储，采用与现有皮肤预览页面结构相容的冲突片段，并同步预览的披风调用参数。清理重复的离线账号命令注册及封装。

## 待实机验证

- 真实微软账号的披风首次读取、切换后显示、强制刷新及网络故障体验。
- Tauri 桌面皮肤预览、系统保存对话框和跨平台路径行为。Windows 文件写入通过临时目录单测验证。

## 已验证

在 Windows 按指定环境变量运行如下命令。

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo fmt --all -- --check` | 0 | 格式检查通过 |
| `cargo clippy --all-targets -- -D warnings` | 0 | 严格 lint 通过 |
| `cargo test` | 0 | 139 项通过，0 项失败 |
| `npm run sdk:check` | 0 | `@mcugl/frontpack-sdk 与内核方法表一致：72 项` |
| `npm run build` | 0 | TypeScript 与 Vite 构建通过，Vite 提示部分 chunk 超过 500 kB |

测试覆盖离线账号、未知账号、未选择账号、Minecraft 档案的 ACTIVE 披风选择、有效 PNG 写入和覆盖、非法 Base64、错误媒体类型、截断 PNG、错误尺寸、超限数据、无效文件名、目录目标、不存在的父目录及受保护路径。方法表测试覆盖 72 项、局部顺序和 Tauri 注册集合一致性。

## 开发入口

- 新增 `src-tauri/src/core/skin_export.rs`，负责数据与路径验证、原子写入和相关测试。
- 更新 `src-tauri/src/commands/accounts.rs`、`src-tauri/src/commands/kernel.rs`、`src-tauri/src/lib.rs`、`src-tauri/src/state.rs`、`src-tauri/src/demo.rs`，处理命令、注册、运行时缓存和账号生命周期。
- 更新 `src-tauri/src/core/avatar.rs`、`src-tauri/src/core/mod.rs`、`src-tauri/src/core/microsoft/mod.rs`、`src-tauri/src/core/microsoft/session.rs`、`src-tauri/src/core/microsoft/xbox.rs`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`，复用头像缓存、现有凭据和档案请求，并使用已有锁定版本的 PNG 解码器。
- 更新 `src/api/commands/accounts.ts`、`src/demo/backend.ts`、`src/pages/AccountPage.tsx`，同步封装、演示行为与现有预览调用。
- 更新 [接口契约](../BACKEND_CONTRACT.md)、[SDK 说明](../KERNEL_SDK.md) 与 [后端任务进度](backend-progress.md)。
