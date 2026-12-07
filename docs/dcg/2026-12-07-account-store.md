# 账号统一持久化与离线账号管理

2026-12-07 · `tauri-feat/account-store` · 基线 `7001f6c`

## 已完成

- `accounts.json` 位于 `mcuglauncher.conf.json` 同目录，内容为 `AccountRecord[]`。每条记录包含 `id`、`kind`、`player`、`uuid`，其中 `kind` 为 `microsoft` 或 `offline`。账号写入通过同目录临时文件、文件同步和原子替换完成。
- 新文件缺失时读取并迁移 `microsoft-accounts.json`。保留旧文件供回溯，此后以新文件为准。微软账号 ID 和 keyring 条目沿用原值，账号文件只保存档案信息。无离线账号时启动会创建并保存 `LocalPlayer`，旧版默认账号选择会迁移到新的稳定 ID。
- `add_offline_account(player)` 使用游戏启动的 `offline_profile` 校验 1–16 位 ASCII 字母、数字或下划线，并派生 `offline:<uuid>`。非法输入返回 `VALIDATION_ERROR`，同名（区分大小写）或同 UUID 返回 `CONFLICT`。成功后 `SavedInfo.changed` 包含 `accounts`，`entityIds` 包含新 ID，当前账号选择保持原值。
- `forget_account(accountId)` 可删除离线账号，并清空当前选中账号的 `activeAccountId`。删除最后一个离线账号后，当前运行期间列表可以没有离线账号，下次启动按默认规则补建 `LocalPlayer`。删除微软账号继续清理系统凭据。
- 账号页的「添加账户」弹窗提供离线用户名输入框和「新建离线账号」按钮。创建后刷新列表并切到离线分类，可在列表上使用「使用」或「忘记」。浏览器演示模式支持在内存中新增、列出和删除离线账号。

## 改动文件

| 文件 | 改动 |
| --- | --- |
| `src-tauri/src/core/microsoft/store.rs` | 统一账号文件读写、迁移、默认账号与记录校验 |
| `src-tauri/src/state.rs` | 启动恢复、旧选择迁移、新增和删除账号、临时目录测试 |
| `src-tauri/src/commands/accounts.rs` | 新增 Tauri 命令与 `SavedInfo` |
| `src-tauri/src/lib.rs`、`src-tauri/src/commands/kernel.rs` | 命令注册与 70 项方法数量断言 |
| `src/api/commands/accounts.ts`、`src/demo/backend.ts` | 前端 API 和内存演示实现 |
| `src/pages/AccountPage.tsx` | 新建表单与离线账号删除入口 |
| `docs/BACKEND_CONTRACT.md`、`docs/dcg/backend-progress.md`、本报告 | 契约、进度与验证记录 |

## 测试覆盖

`tempfile::TempDir` 测试覆盖首次启动创建默认账号、新增落盘和重新打开、重名和非法输入、删除账号及清空已保存的当前选择、删除最后一个离线账号后的补建，以及迁移旧微软文件后保持已选微软账号。

## 验证结果

在 Windows 上使用指定 Cargo 环境变量和工作区临时目录执行。首轮 Clippy 以 101 退出，报告了一个多余借用。修正后复跑整组命令。

| 命令 | 退出码 | 结果行 |
| --- | ---: | --- |
| `cargo fmt --all -- --check` | 0 | 无输出 |
| `cargo clippy --all-targets -- -D warnings` | 0 | ``Finished `dev` profile [unoptimized] target(s) in 40.27s`` |
| `cargo test` | 0 | `test result: ok. 133 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.13s` |
| `npm run dto:generate 2>$null` | 0 | `Generated src/types/generated.ts from accounts.schema.json, common.schema.json, content.schema.json, instances.schema.json, operations.schema.json, tasks.schema.json` |
| `npm run build` | 0 | `✓ 2184 modules transformed.` `✓ built in 6.19s` |

Vite 报告压缩后有超过 500 kB 的代码块，以及 `PLUGIN_TIMINGS` 提示。

## 未覆盖

- 桌面端窗口交互、创建账号后的真实 Minecraft 进程启动、微软在线授权及跨平台凭据库实机行为。
- 磁盘故障注入与多进程同时写入同一个配置目录。
