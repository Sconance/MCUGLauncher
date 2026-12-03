# 实例模组扫描锁范围修复

## 已完成

- `list_instance_mods` 短暂持有后端状态锁，读取实例登记路径、`epoch` 和模组修订号。目录校验和模组扫描交给 Tauri 阻塞线程。
- 扫描后重新加锁核对版本。版本一致时复用快照构造逻辑，版本变化时重扫一次。第二次仍冲突则返回可重试的 `BUSY`，提示“模组目录正在变化，请重试”。
- 仍可查询已登记且未选中的实例。启用、禁用和删除继续在同一临界区内提交磁盘变更和修订号更新。

## 测试范围

- 在临时目录中暂停首轮扫描。测试线程用 `try_lock` 取得全局锁，添加模组文件并更新修订号，随后放行首轮扫描。断言返回第二轮的数据及对应版本。
- 单元测试覆盖修订号冲突后重扫成功。连续两轮冲突、仅 `epoch` 变化及桌面端实际并发查询仍待专项验证。版本检查依赖后端修订号，外部文件改动可能绕过这一检查。

## 已验证

- Windows `cargo test` 退出码为 0。库测试结果为 `66 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`，包含新增的并发测试。本次构建识别的测试总数与任务描述中的 72 项有差异。
- `rustfmt --edition 2024 --check src/commands/instance_mods.rs` 退出码为 0。
- `cargo clippy --all-targets` 退出码为 0。改动文件仅报告原有的 `install_target` 死代码告警。

## 开发入口

- [实例模组命令](../../src-tauri/src/commands/instance_mods.rs)
