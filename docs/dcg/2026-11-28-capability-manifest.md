# 内核能力清单同步报告

更新日期为 2026-11-28，基于 `tauri-feat/下载和启动` 的提交 `4e31b8e`。

## 已接通的桌面端功能

- Fabric、Quilt、Forge 和 NeoForge 的安装与启动，以及内容下载到指定目录均已接通。能力清单仍保留实现接入前的两条记录，第三方前端收到 `false` 后可能隐藏可用入口。
- 从 `DEMO_UNSUPPORTED` 移除 `install_loader` 和 `queue_content_version` 后，两个方法均在 `kernel_manifest.capabilities` 中报告为 `true`。Kernel API、前端包文档和后端总进度已同步为 20 项，后端契约已更新待接通范围。

## 待接通

- `queue_content_version` 仅支持以 `mode=local` 下载到用户指定的现有目录。安装到实例仍返回 `UNSUPPORTED`。第三方前端需要按调用模式判断入口是否可用。（后续已接入实例内安装并改为显式传入 `instanceId`，见 [2026-11-29 报告](2026-11-29-instance-mod-management.md) 与 [后端契约](../BACKEND_CONTRACT.md)。）

## 已验证

- 静态比对工作区与 HEAD，确认 `DEMO_UNSUPPORTED` 从 22 项减至 20 项，只移除了上述两项。剩余条目均存在于 `METHODS` 中。
- `METHODS` 保持 66 项且数组内容未变。按 `NON_KERNEL_COMMANDS` 排除规则核对后，与 `lib.rs` 的公开命令注册一致。
- 核对两处 API 文档数字均为 20。仓库文本检索无旧的方法计数，加载器相关文档区分了已接通的四种加载器和待接通的 OptiFine、LiteLoader 等。`git diff --check` 通过。
- `cargo --version` 找不到可执行文件。因本机缺 Rust 工具链未执行 `cargo test`，留给有工具链的环境验收。验收时在 `src-tauri` 下执行 `cargo test`，确认 `methods_match_registered_commands`、`every_unsupported_method_exists` 和 `manifest_only_lists_real_methods` 通过。

## 开发入口

- [能力清单和注册表测试](../../src-tauri/src/commands/kernel.rs)
- [内容下载命令](../../src-tauri/src/commands/mod_download.rs)
- [Kernel API v1](../KERNEL_API_V1.md)、[后端契约](../BACKEND_CONTRACT.md)和[前端包文档](../FRONTEND_PACKAGE.md)
