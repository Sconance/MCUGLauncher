# 每实例启动选项

2026-12-02 · `tauri-feat/mod-management` · 基线 `667c876`

## 已完成

- `read_launch_options` 返回实例设置及继承状态，使用当前实例显示名和稳定令牌。文件缺失或损坏时继承当前全局配置。
- `save_launch_options` 校验实例和令牌，原子保存设置。`inherit=true` 删除该实例的覆盖，结果包含 `instanceLaunchSettings(instanceId)`。
- 能力清单剩余 19 项 `UNSUPPORTED`。公开方法仍有 68 个，其中包含已注册的 `save_launch_options`。测试同时检查两个计数和该命令的能力状态。

## 存储与启动

文件位于 `<config_dir>/launch-options.json`，与 `mcuglauncher.conf.json` 共用后端已解析的目录。本机按 `LOCALAPPDATA` 与 Tauri 应用标识解析出的 Windows 标准位置为 `C:\Users\94824\AppData\Local\com.mcug.launcher\launch-options.json`。现有目录覆盖和回退规则继续适用。本次测试仅向临时目录写入。

```json
{
  "instances": {
    "<instanceId>": {
      "autoMemory": false,
      "fullScreen": true,
      "ramMb": 4096,
      "width": 1280,
      "height": 720,
      "java": "auto",
      "jvmArguments": "-ea",
      "windowTitle": "Minecraft",
      "server": "example.org:25565",
      "autoChinese": true
    }
  }
}
```

每个值直接保存完整的 `LaunchSettings`。是否继承由实例键是否存在决定，显示名从实例清单获取。写入先在同目录暂存并同步，再原子替换目标文件。

启动时读取有效设置。`ramMb` 生成 `-Xmx`，`java` 用于运行时选择，`width` 和 `height` 用于给游戏传入窗口尺寸。`jvmArguments` 按空白和引号拆分，在主类之前传入 Java。`fullScreen=true` 添加 `--fullscreen`，关闭时沿用游戏自身的窗口设置。`autoChinese=true` 在启动前更新游戏目录 `options.txt` 的语言项，其他选项保留。关闭自动中文时沿用当前语言。共用游戏目录的实例共用这个文件。

非空服务器地址使用旧版 `--server`（附带端口时另传 `--port`），支持 Quick Play 的版本使用 `--quickPlayMultiplayer`。Minecraft 1.20 开始替换了旧参数。[Mojang Java 版 1.20 发布说明](https://feedback.minecraft.net/hc/en-us/articles/16499677456781-Minecraft-Java-Edition-1-20-Trails-Tales)

## 待接通与实机验证

- `windowTitle` 已保存和回读。原版及现有加载器共用的启动入口缺少通用的标题参数，实际窗口由游戏命名。
- `autoMemory` 已保存和回读。后端沿用现有的固定 `ramMb` 堆大小策略。
- Windows 测试验证命令构造与中文语言文件写入。实际游戏窗口、服务器连入和 Linux、macOS 实机行为待验证。

## 实际验证

按指定 PowerShell 环境在 `src-tauri` 运行 `cargo test -j 2`，进程退出码为 **0**。

```text
test result: ok. 72 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.30s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

新增测试覆盖缺失记录继承全局配置、保存回读、删除覆盖、损坏回退、暂存写入失败保留旧文件、JVM 参数解析、语言文件更新，以及旧版和 Quick Play 的 Java 命令构造。构建仍报告现有的 `install_target` 和 `chrono` 未使用警告。

## 改动入口

| 文件 | 关键行 |
| --- | --- |
| `src-tauri/src/launch_options.rs`（新增） | 37 解析有效设置，66 保存或删除，85 原子替换 |
| `src-tauri/src/lib.rs` | 6 注册存储模块，309 为复用的数据目录解析入口 |
| `src-tauri/src/commands/implementation.rs` | 1107 读取，1135 保存 |
| `src-tauri/src/commands/kernel.rs` | 250 校验方法表与未接通能力数 |
| `src-tauri/src/commands/launch.rs` | 68 接受启动并快照有效设置，198 执行启动 |
| `src-tauri/src/core/game_launch.rs` | 135 构造 Java 命令，335 追加游戏参数，362 更新游戏语言，423 验证启动参数 |
| `docs/BACKEND_CONTRACT.md` | 166 读取与保存契约，171 存储位置和继承语义 |
| `docs/dcg/backend-progress.md` | 10 已接通能力 |
| `docs/dcg/remaining-work.md` | 5 更新未接通数 |
| `docs/dcg/2026-12-02-launch-options.md`（新增） | 本报告 |
