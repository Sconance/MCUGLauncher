# 实例内模组安装与磁盘管理

更新日期为 2026-11-29。基于 `tauri` 的 `66f2915`，叠在 PR1（`tauri-feat/mod-management`）之上。

## 已接通的桌面端功能

- `queue_content_version` 在实例模式提交时要求显式传入 `instanceId` 目标实例。从版本令牌读取下载信息，复用现有任务、临时文件和大小及 SHA-1 校验，验证后发布到目标实例的 `mods/`。排队和任务成功均返回目标 `instanceMods` 资源键。
- `list_instance_mods` 读取指定本地实例的磁盘目录。`toggle_mod` 禁止覆盖地重命名，`delete_mod` 删除文件。磁盘变更递增模组修订，刷新查询时重新读盘。
- 核心按目录解析、扫描、元数据和文件操作划分。命令负责目录登记校验、状态锁、错误与 DTO 映射。下载命令和管理命令共用核心文件操作。
- 实例的 `versions/<版本目录>` 上两级为游戏目录。同一游戏目录下的版本共用 `mods/`。路径策略统一校验单一文件名和 Windows 保留名，在规范化的父目录下检查现有子路径，拒绝链接及 Windows 重解析点。Windows 和 macOS 采用大小写不敏感的冲突检查，Linux 保留文件系统的实际语义。文件定位和 ID 使用原始 `OsStr`，DTO 的文件名和路径使用有损 UTF-8 展示。
- Windows 使用 `MoveFileExW`，macOS 使用 `renamex_np`，Linux 使用 `renameat2` 执行禁止覆盖的原子切换。Linux 将可变整数参数转换为 `c_long`，在 `ENOSYS` 或 `EINVAL` 时通过同目录硬链接和删除源文件完成切换。Windows 的 `ModInfo.path` 输出普通盘符或 UNC 路径，内部仍使用规范化路径。路径检查覆盖静态链接，基于路径的操作仍有外部进程并发替换目录的竞态窗口。

## 待接通

- 待在具备 Rust 工具链的环境运行格式、既有与新增 Rust 测试以及 Clippy。待在 Windows、macOS 和 Linux 实机验证下载、刷新和加载器读取。
- 模组元数据扫描读取 `fabric.mod.json` 及 Forge/NeoForge 的 TOML。每个 JAR 返回一条记录，TOML 使用第一个有效的 `[[mods]]` 条目。版本占位符回退到文件名。超过 512 MiB 的 JAR 或超过 256 KiB 的元数据只使用文件名回退。未解析 Quilt 原生 `quilt.mod.json`、嵌套 JAR 和 Manifest 变量。
- 实例卸载、克隆与导出仍在总进度中跟踪。

## 已验证

本次路径修复已静态核对调用点和错误分支。Linux 重命名与回退、Windows 盘符与 UNC 路径的运行验证待补，格式检查和编译由主控执行。

| 检查 | 退出码 | 结果 |
| --- | ---: | --- |
| `cargo --version` | 1 | Windows 命令解释器在当前环境找不到 `cargo`。 |
| `cargo fmt --check` | 1 | 无法启动 Cargo，格式检查未执行。 |
| `cargo fmt` | 1 | 无法启动 Cargo，自动格式化未执行。 |
| `cargo test` | 1 | 无法启动 Cargo，Rust 测试未执行。 |
| `cargo clippy --all-targets -- -D warnings` | 1 | 无法启动 Cargo，Clippy 未执行。 |
| `git diff --check` | 0 | 已跟踪变更通过空白检查。 |

对源码单独比较了 `METHODS` 和 `generate_handler!`。扣除 7 项宿主命令后，两份清单的 66 项名称一致。

新增临时目录用例覆盖空目录、JAR 元数据、损坏与超限回退、同名冲突、越界文件名、重复切换与删除错误、平台大小写、符号链接、Linux 非 UTF-8 文件名以及下载校验失败后的清理。用例执行结果待补。

## 开发入口

- [桌面命令](../../src-tauri/src/commands/instance_mods.rs)和[下载任务](../../src-tauri/src/commands/mod_download.rs)
- [模组核心](../../src-tauri/src/core/instance_mods/mod.rs)和[路径工具](../../src-tauri/src/core/paths.rs)
- [命令契约](../BACKEND_CONTRACT.md)和[后端总进度](backend-progress.md)
