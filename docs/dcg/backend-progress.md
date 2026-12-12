# 后端任务进度

更新日期为 2026-12-12。账号统一持久化基于 `tauri-feat/account-store` 的 `7001f6c`。

## 已实现后端模块

通用第三方登录支持来源存储、Yggdrasil 密码登录与角色查询、OAuth 设备码授权和刷新。[登录后端实现报告](2026-12-09-third-party-login-backend.md)

## 已接通的桌面端功能

| 功能 | 当前进度 |
| --- | --- |
| 外置账号启动 | 外置登录保存规范化的 `apiUrl`，启动读取系统凭据库的 access token 并注入经过大小和 SHA-256 校验的 authlib-injector 1.2.7。普通和直连启动使用同一条准备流程。旧账号缺少地址时需重新登录。真实进服待实机验证。[实现与验证报告](2026-12-12-external-login-launch.md) |
| 披风读取与皮肤导出 | 微软披风按账号缓存并支持从 Minecraft 档案强制刷新。PNG 导出校验数据和路径后原子写入。内核方法表与 SDK 0.1.1 的 72 项同序。真实微软披风与桌面保存流程待实机验证。[实现与验证报告](2026-12-07-cape-and-skin-export.md) |
| 账号存储与离线账号 | 配置目录统一保存微软和离线账号，启动迁移旧微软列表并在缺少离线账号时创建 `LocalPlayer`。账号页支持新建、选用和删除离线账号。桌面界面与真实游戏启动待实机验证。[实现与验证报告](2026-12-07-account-store.md) |
| 微软账号与正版启动 | 设备码授权、Xbox 与 Minecraft 令牌交换、游戏权益检查、系统凭据库、账号重启恢复及以 `msa` 启动。真实微软账号、正版游戏进程与跨平台凭据库实机待验证。[实现与验证报告](2026-12-07-microsoft-login.md) |
| 当前实例和账号 | 将选择 ID 原子写入配置，启动时校验存在性后恢复。删除当前账号、当前实例消失或所属根目录被移除时清除选择。[实现与验证报告](2026-12-07-persist-selection.md) |
| 设置与实例目录 | 按平台初始化配置，持久保存多个游戏根目录。支持系统目录选择器、当前目录和全部登记目录的实例扫描、移除目录登记。移除登记只修改配置。 |
| Windows 低完整性启动与路径选择 | Low 完整性启动时尝试经 Shell 重启一次，重启后仍为 Low 则在创建主窗口前询问。游戏目录、实例 Java、整合包导出位置和离线皮肤入口使用系统选择器。PowerToys Run 实机重启及弹窗交互待验证。[实现与验证报告](2026-12-06-low-integrity-and-path-pickers.md) |
| 实例启动选项 | 支持按实例保存或恢复全局继承。启动使用有效设置，覆盖 Java、内存、尺寸、JVM 参数、全屏、自动中文及服务器地址。[实现与验证报告](2026-12-02-launch-options.md) |
| 原版与加载器安装 | 从 Mojang 或 BMCLAPI 获取原版版本清单，下载并校验客户端、库和资源。从官方 Maven 获取 NeoForge 兼容版本，Forge 和 NeoForge 使用官方无界面安装器。Fabric 与 Quilt 使用官方 Meta API 的继承配置和 Maven 依赖。安装完成后刷新实例清单。 |
| 离线启动与 Java | 原版、NeoForge、Forge、Fabric 和 Quilt 共用启动流程。带加载器的版本按 `inheritsFrom` 合并依赖和参数。已修复 NeoForge 21.4.161 加载原版与补丁客户端时的重复模块闪退。可扫描并选择本机 Java。Java 安装已实现为 Rust 函数，由调用方显式发起。 |
| 模组搜索与下载 | 默认搜索 Modrinth，按需查询版本和文件。支持将校验过大小和 SHA-1 的 JAR 下载到指定目录或安装到显式指定的实例。MC 百科保留为可选来源，CurseForge 查询需要配置 API 密钥。 |
| 磁盘模组管理 | 从启动使用的游戏目录扫描 JAR，读取元数据，支持启用、禁用和删除，返回实例模组刷新键。扫描在全局状态锁外执行，模组修订号变化时重扫一次。 |
| Modrinth 整合包 | Rust 端可预览并安装本地 `.mrpack`，通过压缩包清单下载所需文件，安装游戏和加载器后登记独立游戏目录。 |
| 任务与游戏会话 | 已接入安装、下载和启动任务。支持查询进度和任务结果、按阶段取消及停止游戏。任务随桌面进程保存在内存中。游戏进程输出在配置目录下的 `game-logs/`。 |

## 待接通

- 内核能力清单剩余 8 项未实现。[`save_launch_options` 接通报告](2026-12-02-launch-options.md)；本轮接通的 7 项见[服务器探测与系统命令报告](2026-12-06-server-ping-and-system-commands.md)。
- **加载器与登录。** OptiFine、LiteLoader 等加载器的安装和启动，Minecraft 1.20.1 的旧版 NeoForge 安装与 MUA 在线账号认证。
- **实例与模组管理。** 实例卸载、克隆和导出仍待接通。实例内安装、读取与管理已实现。Windows 已编译验证（65 项测试通过），Linux 实机仍待验证。[实例模组管理报告](2026-11-29-instance-mod-management.md)
- **维护功能。** 整合包页面入口、其他整合包格式、整合包可选文件选择、内容更新、存档备份与恢复，以及任务重启恢复。
- 系统化的未实现接口清单见 [剩余工作与未实现接口清单](remaining-work.md)。

## 已验证

- Windows 披风与皮肤导出验证通过。格式检查、严格 Clippy、139 项 Rust 测试、SDK 72 项顺序校验和前端构建均通过。[验证结果](2026-12-07-cape-and-skin-export.md)

- Windows 账号存储验证通过。格式检查、严格 Clippy、Rust 测试、DTO 生成和前端构建均以 0 退出，133 项 Rust 测试通过。[验证结果](2026-12-07-account-store.md)
- Windows 本轮选择持久化验证通过。格式检查和严格 Clippy 退出码为 0，121 项 Rust 测试通过。[验证结果](2026-12-07-persist-selection.md)
- Windows 严格 Clippy 无警告、格式检查通过，并已配置 GitHub Actions。[CI 与本地验证报告](2026-12-02-ci-lint.md)
- 实例模组扫描锁范围修复已合入；Linux 实机和桌面端并发查询仍待验证。[扫描锁范围修复报告](2026-12-04-instance-mod-scan-lock.md)
- 本次在 Windows + Rust 1.100.1 stable-msvc 运行 73 项 Rust 单元测试，全部通过。此前 Linux 桌面调试构建与浏览器演示构建通过。
- NeoForge 26.3.0.118 在临时目录完成实际安装并被实例扫描识别。用户在 Linux 实机验证 NeoForge 21.4.161 修复后的离线启动。
- Modrinth 的 Sodium 搜索、版本查询及文件下载校验已验证。浏览器演示模式仍使用独立的演示数据。Fabric、Quilt 和 Forge 的临时目录安装与无显示启动结果见 [本次报告](2026-11-26-loader-install-and-launch.md)。
- Modrinth 整合包导入新增四项 Rust 单元测试，累计 65 项通过。Fabulously Optimized 6.5.0 已在 Linux 临时目录完成实际安装并被扫描识别。游戏主菜单仍待实机验证。 [Modrinth 整合包安装报告](2026-11-26-modrinth-pack-install.md)

## 开发入口

- [接口契约](../BACKEND_CONTRACT.md)列出命令参数、返回值和错误模型。DTO 以 [schemas/](../../schemas/) 为准。
- [后端 V2 规范](../BACKEND_V2.md)说明资源快照、修订、任务状态及验收要求。
- [Kernel API v1](../KERNEL_API_V1.md)说明公开接口和兼容约束。[开发环境](../DEVELOPMENT_ENVIRONMENT.md)列出工具链与构建命令。
