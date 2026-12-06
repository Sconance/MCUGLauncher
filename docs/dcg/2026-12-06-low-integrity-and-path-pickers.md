# Windows 低完整性启动与系统路径选择

基线为 `tauri-feat/low-integrity-relaunch`，基于 `tauri` 的 `534acf6`。

## 已接通的桌面端功能

- `run()` 开头读取 Windows 进程令牌的完整性 SID。RID 为 `0x1000` 时视为 Low。无重启标记时，使用 `ShellExecuteW` 的 `open` 动作传入当前程序、原参数和 `--mcugl-relaunched`。调用成功即退出旧进程，失败写 stderr 后继续启动。
- 每个原参数加双引号，保留空参数和空格。内嵌双引号前的反斜杠加倍并补一个反斜杠，参数末尾的反斜杠加倍。
- 已带标记且仍为 Low 时，在 Tauri 的 `setup` 开头显示同步 Win32 消息框。选择「是」继续，选择「否」退出。其它平台跳过检测与重启。
- 游戏目录使用系统目录选择器，实例 Java 与离线皮肤使用系统文件选择器，整合包导出位置使用系统保存对话框。取消选择时保持原状态。
- `pick_save` 接受可选的 `title`、`defaultPath`、`filters`，返回所选路径或 `null`。浏览器演示后端返回 `null`。

## 待接通

- 在 PowerToys Run 下验证 Low → Medium 的实际重启结果、Low 重启确认框以及四个原生选择入口的交互。
- ZIP 写入仍由待实现的 `export_instance` 负责，目前该命令返回 `UNSUPPORTED`。

## 已验证

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo fmt --all -- --check` | 0 | 无格式差异 |
| `cargo clippy --all-targets -- -D warnings` | 0 | `Finished dev profile ... in 2.65s`，零警告 |
| `cargo test` | 0 | `test result: ok. 117 passed; 0 failed` |
| `npm run build` | 0 | `✓ built in 18.31s`，Vite 报告有分块超过 500 kB |

完整性测试覆盖当前 Windows 进程令牌读取、Low RID 判定以及空参数、空格、引号和反斜杠的转义。命令表测试覆盖 `pick_save` 注册。重启和对话框的实际交互留给桌面端验证。

为通过严格 Clippy，Forge 和 NeoForge 安装入口将两个 Java 输入合并为一组，Java 扫描移除了非 macOS 上多余的返回并显式构造 Windows 盘符根目录。

## 开发入口

- [启动完整性检测](../../src-tauri/src/integrity.rs)与 [Tauri 启动入口](../../src-tauri/src/lib.rs)
- [Rust 路径命令](../../src-tauri/src/commands/path_picker.rs)、[前端调用](../../src/api/commands/pathPicker.ts)与[接口契约](../BACKEND_CONTRACT.md)
