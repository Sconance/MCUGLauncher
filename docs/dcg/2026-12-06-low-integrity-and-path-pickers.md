# Windows 低完整性启动与系统路径选择

基线为 `tauri-feat/low-integrity-relaunch`，基于 `tauri` 的 `534acf6`。

## 已接通的桌面端功能

- 实测 `ShellExecuteW("open")` 重启后的进程仍为 Low。现在由 Tauri 的 `setup` 在创建主窗口前调用 `prepare_startup()`，首次检测到 Low 时弹窗询问是否以管理员权限重启，默认选择「否」。
- 用户选择「是」时，使用 `ShellExecuteW` 的 `runas` 动作触发 UAC，传入当前程序、原参数和 `--mcugl-relaunched`。
- 每个原参数加双引号，保留空参数和空格。内嵌双引号前的反斜杠加倍并补一个反斜杠，参数末尾的反斜杠加倍。
- 游戏目录使用系统目录选择器，实例 Java 与离线皮肤使用系统文件选择器，整合包导出位置使用系统保存对话框。取消选择时保持原状态。
- `pick_save` 接受可选的 `title`、`defaultPath`、`filters`，返回所选路径或 `null`。浏览器演示后端返回 `null`。

## 启动流程

```text
Tauri setup → prepare_startup()
├─ 非 Windows 或完整性 RID 不是 0x1000 → 正常启动
└─ Windows Low
   ├─ 已带 --mcugl-relaunched → 写一行 stderr → 继续以受限权限启动
   └─ 无标记 → 弹窗询问是否以管理员权限重启（默认「否」）
      ├─ 否 → 继续以受限权限启动
      └─ 是 → ShellExecuteW("runas") → UAC
         ├─ 成功 → 旧进程以 0 退出，新进程携带重启标记
         └─ 失败或取消 → 写一行 stderr → 继续以受限权限启动
```

`ShellExecuteW` 返回值转为 `isize` 后，大于 32 表示启动成功，小于或等于 32 表示失败。失败时立即读取 Win32 扩展错误，日志同时记录 Shell 返回值和扩展错误。UAC 取消（扩展错误可为 `ERROR_CANCELLED`）走同一个失败分支。[Microsoft 的 ShellExecuteW 文档](https://learn.microsoft.com/windows/win32/api/shellapi/nf-shellapi-shellexecutew)

## 待验证与实现

- 在 Windows 桌面验证 Low 启动时的默认按钮、拒绝、接受及取消 UAC，并验证新进程的完整性级别及四个原生选择入口。
- ZIP 写入仍由待实现的 `export_instance` 负责，目前该命令返回 `UNSUPPORTED`。

## 本次验证

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo fmt --all -- --check` | 0 | 无格式差异 |
| `cargo clippy --all-targets -- -D warnings` | 0 | `Finished dev profile [unoptimized] target(s) in 1m 10s`，零警告 |
| `cargo test` | 0 | `test result: ok. 118 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.02s` |

原路径选择器改动的 `npm run build` 验证为退出码 0，Vite 报告有分块超过 500 kB。

完整性测试覆盖当前 Windows 进程令牌读取、Low RID 判定、重启标记的精确匹配，以及空参数、空格、引号和反斜杠的转义。命令表测试覆盖 `pick_save` 注册。Win32 消息框与 UAC 的交互依赖桌面会话及人工选择，留待实机验证。

为通过严格 Clippy，Forge 和 NeoForge 安装入口将两个 Java 输入合并为一组，Java 扫描移除了非 macOS 上多余的返回并显式构造 Windows 盘符根目录。

## 开发入口

- [启动完整性检测](../../src-tauri/src/integrity.rs)与 [Tauri 启动入口](../../src-tauri/src/lib.rs)
- [Rust 路径命令](../../src-tauri/src/commands/path_picker.rs)、[前端调用](../../src/api/commands/pathPicker.ts)与[接口契约](../BACKEND_CONTRACT.md)
