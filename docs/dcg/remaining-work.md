# 剩余工作与未实现接口清单

更新日期 2026-12-06。基于 `tauri` 分支的 `55b90565`，本轮把 7 个命令从
`UNSUPPORTED` 接通，`cargo test --lib` 在 Windows + Rust 1.100.1 stable-msvc
本机实测 **100 passed / 0 failed**。实现细节见
[服务器探测与系统命令报告](2026-12-06-server-ping-and-system-commands.md)。

## 1. 完全未打通的接口（返回 `UNSUPPORTED`，共 13 项）

以下 13 个命令在 `kernel_manifest.capabilities` 中标记为 `false`，调用时统一返回结构化 `UNSUPPORTED` 错误：

| 域 | 未实现接口 | 说明 |
| --- | --- | --- |
| 账号/登录（4 项） | `start_login`、`get_login_session`、`select_login_profile`、`cancel_login` | 在线登录 OAuth 全链路未接，当前仅支持离线账号 |
| 存档（2 项） | `backup_saves`、`restore_save` | `list_save_backups` 仅返回演示数据，备份与恢复执行未做 |
| 实例维护（3 项） | `apply_uninstall`、`clone_instance`、`export_instance` | `preview_uninstall` 可生成卸载计划，执行卸载、克隆与导出未做 |
| 内容更新（3 项） | `check_updates`、`preview_updates`、`apply_updates` | 模组与内容更新检查、计划预览及应用未做 |
| 启动选项（1 项） | `save_launch_options` | 实例级启动参数保存未做；`read_launch_options` 仅回显全局默认配置 |

## 2. 部分实现 / 有边界限制

- **`install_loader`**：已打通 Fabric、Quilt、Forge、NeoForge；OptiFine 与 LiteLoader 不支持（`Loader::parse` 失败）；不提供 NeoForge 1.20.1 旧版；Forge 仅支持 1.20.1+ 正式版数字版本。
- **`launch_to_server`**：地址解析与参数拼装已实现，1.20+ 用 `--quickPlayMultiplayer` 直接进服，更早版本退回 `--server`/`--port`（只预填列表）。**未实机验证真实游戏直连**。
- **`ping_server`**：Server List Ping 协议已实现，超时 8 秒，失败返回 `online=false` 而非命令错误。**未对真实服务器联调**。
- **`test_data_source`**：`http` 走纯 std，`https` 走 `reqwest`。**未对真实 URL 跑过**。
- **`set_offline_skin`**：PNG 校验、复制到数据目录、data URL 显示均已实现。仅对离线账号生效。
- **`queue_content_version`**：`mode=instance` 与 `mode=local` 均已实现；`BookmarksSection.tsx` 未传 `instanceId` 的问题本轮已修。
- **数据持久化**：账号、服务器收藏、内容收藏、社区内容与任务队列均为内存态，应用重启后丢失；目前仅 `launcher_config` 落盘。
- **`java_install::install_java`**：仅作为 Rust 内部函数实现，尚未暴露对应的 Tauri 命令入口。
- **整合包**：仅支持本地 `.mrpack` 预览与安装；CurseForge ZIP 格式、可选文件选择以及前端整合包页面入口均未实现。

## 3. 功能层面缺口（跨接口）

- **在线账号认证**：OAuth 登录流程、令牌刷新与皮肤设置全链路未接通。
- **存档备份与恢复**：缺少真实世界存档扫描、打包备份与恢复流程。
- **实例卸载、克隆与导出**：缺少实例文件清理执行、副本克隆及导出打包能力。
- **内容更新机制**：缺少已安装内容版本对比、更新计划生成与批量应用能力。
- **每实例启动选项持久化**：缺少按实例独立保存和读取 JVM / 启动参数的能力。
- **业务状态持久化**：账号、内容收藏、服务器收藏与任务队列缺乏本地持久化及重启恢复机制。

## 4. 验证缺口

- **真实游戏直连**：`launch_to_server` 的两条参数分支都只做了参数级验证。
- **真实服务器 ping**：只对本地假服务端与拒绝连接的端口验证过；真实服务器（Paper / Fabric / 代理）的 MOTD 变体需要实机确认。
- **Linux 实机与分支验证**：Linux 下的 `renameat2` 原子重命名及回退分支，以及桌面实机操作（模组启用/禁用/删除、内容安装到实例、Fabric / Quilt / Forge 游戏主菜单进入）尚未在 Linux 实机验证。
- **测试覆盖环境**：当前 100 项 Rust 单元测试仅在 Windows + Rust 1.100.1 stable-msvc 本机运行通过，尚缺 Linux / macOS 工具链下的全量回归验证。

## 开发入口

- [后端任务进度](backend-progress.md)记录已接通的桌面端能力、当前基线及阶段性验证状态。
- [接口契约](../BACKEND_CONTRACT.md)列出命令参数、返回值及统一错误模型。
- [Kernel API v1](../KERNEL_API_V1.md)说明公开方法表、能力清单与兼容约束。
