# 剩余工作与未实现接口清单

更新日期为 2026-12-02。基于分支 `tauri-feat/mod-management` 的 `667c876` 及本次工作区改动，`cargo test` 在 Windows + Rust 1.100.1 stable-msvc 实测 **72 passed / 0 failed**。

## 1. 完全未打通的接口（返回 `UNSUPPORTED`，共 19 项）

以下 19 个命令在 `kernel_manifest.capabilities` 中标记为 `false`，调用时统一返回结构化 `UNSUPPORTED` 错误。

| 域 | 未实现接口 | 说明 |
| --- | --- | --- |
| 账号/登录（4 项） | `start_login`、`get_login_session`、`select_login_profile`、`cancel_login` | 在线登录 OAuth 全链路未接，当前仅支持离线账号 |
| 皮肤（1 项） | `set_offline_skin` | 本地离线皮肤设置与清除未实现 |
| 服务器（2 项） | `ping_server`、`launch_to_server` | 服务器收藏增删改已实现，保存在内存中。待接通状态探测与独立直连命令 |
| 存档（2 项） | `backup_saves`、`restore_save` | `list_save_backups` 仅返回演示数据，备份与恢复执行未做 |
| 实例维护（3 项） | `apply_uninstall`、`clone_instance`、`export_instance` | `preview_uninstall` 可生成卸载计划，执行卸载、克隆与导出未做 |
| 内容更新（3 项） | `check_updates`、`preview_updates`、`apply_updates` | 模组与内容更新检查、计划预览及应用未做 |
| 系统交互（4 项） | `open_folder`、`reset_window`、`verify_key`、`test_data_source` | 目录打开、窗口重置、密钥校验与数据源连通性测试未接通 |

## 2. 部分实现 / 有边界限制

- **`install_loader`**：已打通 Fabric、Quilt、Forge、NeoForge；OptiFine 与 LiteLoader 不支持（`Loader::parse` 失败）；不提供 NeoForge 1.20.1 旧版；Forge 仅支持 1.20.1+ 正式版数字版本。
- **`queue_content_version`**：`mode=instance` 与 `mode=local` 均已实现；上游遗留 `BookmarksSection.tsx:67` 仍以旧三参数调用，触发后会返回 `VALIDATION_ERROR`。
- **数据持久化。** 全局配置和实例启动选项已落盘。账号、服务器收藏、内容收藏、社区内容与任务队列均保存在内存中。
- **`save_launch_options`。** 已接通保存和恢复继承，能力清单报告为 `true`。[实现与验证报告](2026-12-02-launch-options.md)
- **`java_install::install_java`**：仅作为 Rust 内部函数实现，尚未暴露对应的 Tauri 命令入口。
- **整合包**：仅支持本地 `.mrpack` 预览与安装；CurseForge ZIP 格式、可选文件选择以及前端整合包页面入口均未实现。

## 3. 功能层面缺口（跨接口）

- **在线账号认证**：OAuth 登录流程、令牌刷新与皮肤设置全链路未接通。
- **服务器探测与独立直连命令。** `ping_server` 和 `launch_to_server` 待接通。实例设置中的服务器地址已通过 `launch_game` 传入。
- **存档备份与恢复**：缺少真实世界存档扫描、打包备份与恢复流程。
- **实例卸载、克隆与导出**：缺少实例文件清理执行、副本克隆及导出打包能力。
- **内容更新机制**：缺少已安装内容版本对比、更新计划生成与批量应用能力。
- **业务状态持久化**：账号、内容收藏、服务器收藏与任务队列缺乏本地持久化及重启恢复机制。

## 4. 验证缺口

- **Linux 实机与分支验证**：Linux 下的 `renameat2` 原子重命名及回退分支，以及桌面实机操作（模组启用/禁用/删除、内容安装到实例、Fabric / Quilt / Forge 游戏主菜单进入）尚未在 Linux 实机验证。
- **测试覆盖环境。** 本次 72 项 Rust 单元测试在 Windows + Rust 1.100.1 stable-msvc 通过，Linux 和 macOS 的全量回归待验证。

## 开发入口

- [后端任务进度](backend-progress.md)记录已接通的桌面端能力、当前基线及阶段性验证状态。
- [接口契约](../BACKEND_CONTRACT.md)列出命令参数、返回值及统一错误模型。
- [Kernel API v1](../KERNEL_API_V1.md)说明公开方法表、能力清单与兼容约束。
