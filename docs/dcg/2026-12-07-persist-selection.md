# 当前实例与账号选择持久化

2026-12-07。基于 `tauri-feat/low-integrity-relaunch` 的 `9278cd1`。

## 已完成

- `LauncherConfig` 新增 `selected_instance_id` 和 `active_account_id`。两者均为 `Option<String>`，在 `mcuglauncher.conf.json` 中使用 `selectedInstanceId` 和 `activeAccountId`。旧文件缺少字段时按空选择加载，保存空选择时省略对应字段。
- `Backend::open` 扫描当前游戏根目录后，按稳定 ID 校验实例清单和账号列表。有效 ID 恢复为当前选择，失效 ID 清空。启动时尝试将清理结果写回，写回失败只记录日志。
- `select_instance` 和 `select_account` 在状态锁内校验 ID 并复用 `LauncherConfig::save`。现有实现将配置写入同目录临时文件，同步后原子替换目标文件。落盘成功才更新内存选择和相应资源修订号，选择操作沿用原有的设置修订号语义。
- 删除当前账号时清空选择。切换目录、移除当前实例所属根目录、安装或导入后重扫时，配置和实例清单同步清理失效选择。移除根目录登记保留磁盘文件。
- `get_overview` 继续提供可空的实例和账号 ID。账号列表沿用现有演示数据，账号记录和登录会话的持久化仍待接通。

## 改动文件

| 文件 | 内容 |
| --- | --- |
| `src-tauri/src/launcher_config.rs` | 可选配置字段及实例存在性校验 |
| `src-tauri/src/state.rs` | 启动恢复、选择与删除操作的原子写入、重启测试 |
| `src-tauri/src/demo.rs` | 实例清单替换时同步选择，将账号操作迁入真实后端 |
| `src-tauri/src/commands/state.rs`、`src-tauri/src/commands/accounts.rs` | 接入持久化后端方法 |
| `src-tauri/src/commands/settings.rs` | 目录切换、移除时清理实例选择及测试 |
| `src-tauri/src/commands/vanilla.rs`、`src-tauri/src/commands/modrinth_pack.rs` | 安装或导入后重扫时清理失效选择 |
| `docs/BACKEND_CONTRACT.md`、`docs/dcg/backend-progress.md`、本文 | 配置行为、进度与验证记录 |

## 已验证

新增的 `TempDir` 用例覆盖通过后端选择后重开恢复、实例清单缺少已选 ID 与账号列表缺少已选 ID 时释放选择并清理配置、旧配置缺少字段时加载成功、删除当前账号后重开仍为空，以及移除当前根目录后磁盘选择清空且实例文件保留。

在 Windows 的 `src-tauri` 目录下，按任务指定的 Cargo、编译器及临时目录环境执行。

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo fmt --all -- --check` | 0 | 格式检查通过 |
| `cargo clippy --all-targets -- -D warnings` | 0 | 严格 Clippy 检查通过 |
| `cargo test` | 0 | 121 项通过，0 项失败 |

## 待接通

在线账号认证与账号记录持久化仍见[后端任务进度](backend-progress.md)。
