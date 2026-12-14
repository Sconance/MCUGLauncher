# 前后端契约（Tauri 命令与事件）

> 本文记录当前 V2 接口，是前后端实现的基准。设计原则与迁移验收记录见 [BACKEND_V2.md](BACKEND_V2.md)。

前端通过 `src/api/commands/` 和 `@mcugl/frontpack-sdk` 调用后端。**所有读取与写入都是命令**。前端不依赖事件推送；需要刷新时由页面在命令返回后调用对应的查询命令。事件仅作为后端可选的通知能力保留。

本文档是唯一的契约清单：改动命令名、参数或事件时必须同步修改本文档、`src/api/commands/*.ts` 与 `src/types/launcher.ts`。

第三方前端整体替换前端时使用的对外接口（`kernel_manifest`、本地目录加载、`window.__MCUGL__`、版本兼容规则）见 [KERNEL_API_V1.md](KERNEL_API_V1.md)（协议标识 `mcugl.kernel/v1`）。本文档仍是方法语义的基准。

第三方前端的安装与分发格式（`.mcuglf`）、导入/切换/卸载命令以及它们各自的错误码见 [FRONTEND_PACKAGE.md](FRONTEND_PACKAGE.md)。这四个命令是宿主管理接口，不属于内核方法表。

前端作者使用的 TypeScript 类型客户端见 [KERNEL_SDK.md](KERNEL_SDK.md)（`@mcugl/frontpack-sdk`）；它只固化类型与错误模型，不改变本文档定义的方法语义。

DTO 的结构以 [schemas/](../schemas/) 下的领域 Schema 为单一机器可读来源；TypeScript 通过生成文件消费 Schema，Rust 通过 Typify 在编译期生成类型，本文档只描述命令语义。

## 通用第三方登录

Yggdrasil 密码登录与 OAuth 设备码登录已接入桌面账号登录。登录成功后可使用保存的外置账号启动游戏。[登录后端实现](dcg/2026-12-09-third-party-login-backend.md) · [外置账号启动实现](dcg/2026-12-12-external-login-launch.md)

OAuth 来源可以在本地 `login-sources.json` 中保存可选的 `clientId`、`scope`、`deviceCodePath` 和 `tokenPath`。登录调用可以逐字段覆盖预设。存储格式兼容原有的 `schemaVersion: 1` 文件。[预设字段与默认行为](dcg/2026-12-09-third-party-login-backend.md)

## 桌面内核能力限制

OptiFine、LiteLoader 等加载器的安装和启动、内容更新检查与执行尚未接入真实内核，相应命令返回结构化 `UNSUPPORTED` 错误，操作不会执行。外置登录（Yggdrasil / OAuth）已通过 `start_third_party_login` 接入，`start_login` 的 `provider = mua` 仍返回 `UNSUPPORTED`。

任务状态使用小写 `queued`、`running`、`paused`、`cancelling`、`succeeded`、`failed`、`cancelled`；`allowedActions` 是后端计算的可执行动作。提交阶段禁止中断，取消请求不等于清理完成，终态才可删除。未知任务返回 `NOT_FOUND`，非法转换返回 `CONFLICT`。任务队列仅在内存中保存，重启重置。

`TaskInfo` 包含 `kind`、可空 `instanceId`、`status`、`phase`、可空结构化 `progress`、`allowedActions`、可空 `error/result` 以及 UTC RFC3339 的 `createdAt/updatedAt`。未知总量使用 `progress.total = null`，前端显示不确定进度，不伪造百分比。

## 1. 约定

- **命令名**：`snake_case`，动词在前，例如 `get_overview`、`save_server`。
- **参数**：前端传 `camelCase` 键（Tauri 默认映射到 Rust 的 `snake_case` 参数），可省略的参数在 Rust 侧声明为 `Option<T>`。
- **返回值**：`camelCase` 的强类型 DTO，与 `src/types/launcher.ts` 一致；失败通过 `Err(ApiError)` 抛出，前端包装为 `BackendError`。
- **错误**：统一为 `{ code, message, retryable, fieldErrors? }`。表单校验失败时 `fieldErrors` 返回字段到错误消息的映射。当前错误码包括 `VALIDATION_ERROR`、`NOT_FOUND`、`CONFLICT`、`BUSY`、`AUTH_REQUIRED`、`NETWORK_ERROR`、`IO_ERROR`、`PLAN_EXPIRED`、`INTERNAL_ERROR` 与 `UNSUPPORTED`。
- **写入结果**：写命令返回 `{ message, changed, entityIds }`；`changed` 列出受影响的资源键，前端随后按资源键读取对应独立资源。
- **事件（可选）**：后端可以继续 `emit`，但前端当前不订阅；内核重写时不需要实现事件。

前端统一入口：

```ts
import { call } from "../api/invoke";
const overview = await call<ResourceSnapshot<LauncherOverview>>("get_overview");
```

## 2. 命令

### 状态

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `get_overview` | — | `ResourceSnapshot<LauncherOverview>` | 应用版本与当前实例、账号 ID |
| `get_settings` | — | `ResourceSnapshot<SettingsInfo>` | 全局设置 |
| `list_accounts` | — | `ResourceSnapshot<AccountInfo[]>` | 本机账号 |
| `list_instances` | — | `ResourceSnapshot<InstanceCatalogInfo>` | 当前游戏根目录的本地实例与版本分组 |
| `list_all_instances` | — | `InstanceCatalogInfo` | 扫描全部已登记游戏目录并合并返回本地实例 |
| `list_instance_mods` | `instanceId` | `ResourceSnapshot<ModInfo[]>` | 扫描指定已登记本地实例的磁盘模组，允许查询未选中的实例 |
| `list_servers` | — | `ResourceSnapshot<SavedServerInfo[]>` | 服务器收藏 |
| `list_bookmarks` | — | `ResourceSnapshot<FavoriteInfo[]>` | 内容收藏 |
| `select_instance` | `instanceId` | `SavedInfo` | 按稳定 ID 切换当前实例；不存在时返回 `NOT_FOUND` |

### 启动

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `launch_game` | `instanceId`, `accountId` | `LaunchAcceptedInfo` | 启动当前目录中的原版、NeoForge、Forge、Fabric 或 Quilt 实例，支持离线、微软和外置账号。提交后返回会话与准备任务 ID |
| `launch_to_server` | `instanceId`, `accountId`, `serverAddress` | `LaunchAcceptedInfo` | 按指定服务器地址直连启动实例，临时覆盖该次启动的目标服务器地址 |

两种启动命令均从所选外置账号的本地记录读取 `apiUrl`，并从系统凭据库读取 access token。后端使用账号的角色名和 UUID 构造游戏参数，`user_type` 为 `mojang`。旧记录缺少 `apiUrl` 时，启动请求返回 `AUTH_REQUIRED`，提示“请重新登录该外置账号”。缺少有效格式的凭据时，准备任务报认证错误。启动前直接使用已保存的令牌，令牌是否仍可用由游戏连接认证服务时判定。

准备任务校验 `<config_dir>/authlib-injector/authlib-injector-1.2.7.jar`。缓存缺失或校验失败时从官方 GitHub Release 下载，校验 344,477 字节的文件大小与发布摘要 SHA-256，随后通过同目录临时文件原子替换。请求超时为 30 秒，最多读取预期长度加 1 字节。失败消息提供本地缓存路径和手动放置提示。后端在 classpath 前传入单个 JVM 参数 `-javaagent:<JAR 绝对路径>=<apiUrl>`。[官方发布资产](https://github.com/yushijinhun/authlib-injector/releases/expanded_assets/v1.2.7)

### 服务器

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `save_server` | `name`, `address`, `id?`, `instanceId?` | `SavedInfo` | 按稳定 ID 新增或更新，重复地址返回 `CONFLICT` |
| `delete_server` | `id` | `SavedInfo` | 按稳定 ID 删除收藏；不存在时返回 `NOT_FOUND` |
| `ping_server` | `address` | `ServerPingInfo` | 查询在线状态 |

### 账号

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `read_avatar` | `accountId?`, `refresh?` | `AvatarInfo` | 当前或指定账号的头像 |
| `read_cape` | `accountId?`, `refresh?` | `string \| null` | 省略账号 ID 时使用当前选择。返回披风图片 URL 或 PNG data URL。离线账号及没有启用披风的微软账号返回 `null` |
| `export_skin` | `path`, `dataUrl` | `string` | 把 PNG 皮肤写入指定文件并返回成功消息 |
| `start_login` | `provider`, `account?`, `password?` | `LoginSessionInfo` | 桌面端 `microsoft` 申请设备码，返回 `awaitingAuthorization` 并启动后台轮询。MUA 返回 `UNSUPPORTED` |
| `get_login_session` | `authSessionId` | `LoginSessionInfo` | 查询当前进度或终态，未知会话返回 `NOT_FOUND` |
| `select_login_profile` | `authSessionId`, `profileId?` | `LoginSessionInfo` | 保留给多档案服务。微软的单一档案自动保存，可用该档案的 UUID 或账号 ID 重复确认，也可省略 `profileId` |
| `cancel_login` | `authSessionId` | `LoginSessionInfo` | 取消进行中的会话，唤醒并停止轮询。已结束的会话返回原状态 |
| `select_account` | `accountId` | `SavedInfo` | 按稳定 ID 切换当前账号，推送 `state`、`avatar` |
| `add_offline_account` | `player` | `SavedInfo` | 创建离线账号。成功时 `changed` 包含 `accounts`，`entityIds` 包含新账号 ID |
| `forget_account` | `accountId` | `SavedInfo` | 按稳定 ID 移除账号，并清空被删除账号的当前选择。微软账号同时移除系统凭据。未知账号返回 `NOT_FOUND` |
| `set_offline_skin` | `path` | `AvatarInfo` | 设置/清除本地皮肤，推送 `avatar` |

`read_cape` 优先使用当前账号的状态缓存，再检查按账号保存的进程内缓存和有效的 Mojang 头像披风缓存。`refresh: true` 绕过这些缓存，使用现有微软凭据读取 Minecraft Java 档案，选择 `capes` 中处于 `ACTIVE` 的有效图片地址。网络请求在全局状态锁外进行。缺少有效账号时返回 `NOT_FOUND`，网络异常返回可重试的 `NETWORK_ERROR`。

`export_skin` 接收 `data:image/png;base64,...`，解码后需要是完整的静态 PNG，大小最多 2 MiB。宽度为 64 到 1024 间的 64 的整数倍，高度等于宽度或其一半。目标父目录必须已存在，扩展名为 `.png`（大小写不敏感）。禁止写入启动器数据目录和受保护的系统目录，目标不能是目录、符号链接或其他非普通文件。校验成功后原子替换目标文件。输入无效时返回对应 `dataUrl` 或 `path` 的 `VALIDATION_ERROR`，写入失败返回 `IO_ERROR`。

设备码阶段返回 `authSessionId`、`authorizationUrl` 和 `userCode`。浏览器打开 `authorizationUrl`，需要时粘贴 `userCode`。后端按 Microsoft 提供的间隔轮询，`slow_down` 后增加五秒。授权后自动完成 Xbox 和 Minecraft 认证、检查权益并保存 Java 档案，返回 `succeeded { authSessionId, accountId }`。授权拒绝和认证错误返回 `failed` 与结构化错误，设备码失效返回 `expired`。会话存在于内存，进程重启会清除。只要取消先于账号保存，正在途中的网络请求就不会导致迟到的账号写入。当前账号通过 `select_account` 切换。

与 `mcuglauncher.conf.json` 同目录的 `accounts.json` 保存账号记录数组。每条记录包含 `id`、`kind`（`offline`、`microsoft` 或 `external`）、`player`、`uuid`。外置账号还保存规范化后的 `apiUrl` 和它的 SHA-256 `sourceId`，令牌保存在系统凭据库。账号列表通过同目录临时文件原子替换。启动时仅在新文件缺失时迁移旧 `microsoft-accounts.json`，保留旧文件和微软账号 ID。若列表没有离线账号，启动时创建并保存 `LocalPlayer`。当前选择由配置中的 `activeAccountId` 保存，旧版默认离线账号的选择会迁移到新的 `LocalPlayer` ID。

离线用户名须为 1–16 位 ASCII 字母、数字或下划线，使用与离线启动相同的校验。非法名称返回 `VALIDATION_ERROR`，列表已有同名（区分大小写）或同 UUID 的账号则返回 `CONFLICT`。ID 使用 `offline:<uuid>`，UUID 由 `OfflinePlayer:<player>` 派生。创建后可通过 `select_account` 选用。

微软 refresh token、Minecraft access token 与其到期时间保存在 Windows Credential Manager、macOS Keychain 或 Linux Secret Service。令牌不进入 DTO 或账号 JSON。在线启动使用 `msa` 与有效的 Minecraft access token，按账号串行刷新，Minecraft 令牌使用服务端的 `expires_in`。

### 设置与系统

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `save_settings` | `patch`（`AppSettingsPatch`）、`expectedRevision` | `SavedInfo` | 按预期修订号更新，过期返回 `CONFLICT`。传入 `root` 时登记或切换游戏目录并刷新该目录的实例 |
| `remove_game_root` | `root`, `expectedRevision` | `SavedInfo` | 从已登记目录列表移除路径，不删除磁盘文件；移除当前目录时切换到列表首项并刷新实例 |
| `scan_java` | — | `JavaInfo[]` | 探测已配置的 Java、`JAVA_HOME`、`PATH`、系统常用安装目录与启动器管理的运行时 |
| `save_custom_sources` | `sources`（`DataSourceSet`）、`expectedRevision`、`activate?` | `SavedInfo` | 保存自定义数据源，`activate` 为真时在同一次写入中启用 |
| `use_data_sources` | `mode`（`default` / `custom`）、`expectedRevision` | `SavedInfo` | 切换默认或自定义数据源 |
| `test_data_source` | `name`, `url` | `TestResultInfo` | 测试数据源 |
| `reset_window` | — | `SavedInfo` | 恢复默认窗口尺寸 |
| `open_folder` | `kind` | `SavedInfo` | 打开目录（`root`/`config`/`saves`/`version`） |
| `read_log` | — | `string` | 本次运行最近 500 条启动器记录，游戏进程日志另存于 `game-logs/` |
| `get_system_info` | — | `SystemInfoInfo` | `os` 为二进制的目标操作系统标识，`data` 为实际的启动器配置目录 |
| `verify_key` | `role`, `key` | `KeyResultInfo` | 校验社区/管理员密钥 |

启动时读取 `mcuglauncher.conf.json`，文件缺失时创建默认配置。Linux 使用 `$XDG_DATA_HOME/com.mcug.launcher/`（默认 `~/.local/share/com.mcug.launcher/`），Windows 使用 `%LOCALAPPDATA%\com.mcug.launcher\`，macOS 使用 `~/Library/Application Support/com.mcug.launcher/`。

标准目录不可写时（沙箱、受控文件夹访问、ACL 损坏、便携部署）按以下顺序退到第一个真正可写的目录，并在 `get_system_info.data` 中报告实际使用的位置：`MCUGL_DATA_DIR` 环境变量 → `%LOCALAPPDATA%\MCUGLauncher\` → 程序所在目录的 `mcugl-data\` → 临时目录的 `MCUGLauncher-data\`。设置 `MCUGL_DATA_DIR` 表示显式指定，写不进去会直接报错退出，不再静默换目录。数据目录在启动早期用写探针验证，不可写时弹窗说明原因并退出，而不是 panic。

首次初始化时，默认游戏根目录分别是 Linux 的 `~/.minecraft`、Windows 的 `%APPDATA%\.minecraft` 和 macOS 的 `~/Library/Application Support/minecraft`。此时只保存目录路径。已有配置优先，读取失败时报告错误并保留原文件。设置写入先校验 `expectedRevision`，过期时返回 `CONFLICT`，写盘成功后更新内存状态和修订号。

配置文件的 `gameRoots` 按列表保存目录，第一项为当前目录。启动时会迁移旧文件的 `root` 字段。`get_settings.root` 仍返回当前目录，新增目录使用已存在的绝对路径，`list_instances` 读取当前目录的实例，`list_all_instances` 扫描全部登记目录并合并实例清单。移除目录仅更新配置，不删除磁盘文件。

`mcuglauncher.conf.json` 使用可选字段 `selectedInstanceId` 和 `activeAccountId` 保存当前选择。旧配置缺少字段时，对应选择为空。启动时仅在 ID 仍存在于当前目录的实例清单或账号列表时恢复，空选择在配置文件中省略，在 `get_overview` 中返回 `null`。切换选择时原子替换配置文件。删除当前账号、刷新后实例已不在清单中，或移除当前实例所属根目录时，清除对应选择。

### 存档

存档操作跟随当前选中实例的实际游戏目录。使用共享目录的实例共用备份，隔离实例各自保存。启动器识别 `saves/` 中含 `level.dat` 的世界，并在配置目录下写入 `backups/<游戏目录路径哈希>/save-<时间戳>/<世界名>/`。游戏目录移动后，旧备份仍在原哈希目录中。恢复遇到同名世界时，使用 `<世界名>-restored-<时间戳>`。列表查询不创建目录。

备份、恢复、克隆、导出和卸载在阻塞线程执行。命令返回时操作已结束。启动器管理的游戏或任务仍在运行时会返回 `BUSY`。操作前也应关闭其他启动器打开的游戏。

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `list_save_backups` | — | `SaveBackupInfo[]` | 存档备份列表 |
| `backup_saves` | — | `SavedInfo` | 备份当前实例游戏目录中的全部世界 |
| `restore_save` | `id`, `world` | `SavedInfo` | 恢复一个世界，同名时另存副本 |

### 任务与游戏

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `list_tasks` | — | `ResourceSnapshot<TaskInfo[]>` | 带独立修订号的任务列表 |
| `task_action` | `id`, `action`（`pause`/`resume`/`cancel`/`delete`） | `SavedInfo` | 任务操作，推送 `tasks` |
| `list_game_sessions` | — | `ResourceSnapshot<GameSessionInfo[]>` | 带独立修订号的游戏会话 |
| `stop_game` | `sessionId` | `SavedInfo` | 请求结束该启动器启动的游戏进程，进程退出后更新会话状态 |

已接入的加载器与原版共用启动流程。启动继承版本前按 `inheritsFrom` 解析父子配置，合并客户端 JAR、资源、依赖和启动参数。Java 选择使用解析配置要求的主版本。有显式 Java 路径时使用该路径，否则从本机选择满足要求的运行时。启动前检查游戏文件并准备原生库与旧版资源，启动后记录进程和退出状态。每次启动的标准输出和错误输出写入配置目录的 `game-logs/`。

### 内容与版本

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `search_content` | `category`, `query`, `game?`, `loader?` | `ContentSearchResult` | 桌面端默认查询 Modrinth 模组索引，每次最多 100 条，供页面分页 |
| `list_content_versions` | `id`, `requestId?`, `game?`, `loader?` | `ResourceVersionsInfo` | 按项目 ID 查询对应来源，返回真实版本、文件名和十分钟有效的令牌 |
| `queue_content_version` | `token`, `versionId`, `mode?`, `path?`, `instanceId?` | `SavedInfo` | `mode=local` 下载到指定现有目录，`mode=instance` 安装到 `instanceId` 指定的实例 `mods/`，`entityIds` 包含任务 ID |
| `toggle_bookmark` | `id`, `name`, `description`, `kind` | `SavedInfo` | 收藏/取消收藏，推送 `state` |
| `list_vanilla_versions` | — | `VanillaVersionInfo[]` | 桌面端从 Mojang 或 BMCLAPI 获取原版版本清单 |
| `install_vanilla` | `minecraftVersion` | `SavedInfo` | 在当前游戏目录提交原版安装任务，以版本 ID 为实例名，`entityIds` 包含任务 ID |
| `list_loaders` | `minecraftVersion`, `loader` | `LoaderListInfo` | NeoForge、Forge、Fabric 和 Quilt 从各自的官方索引查询兼容版本 |
| `install_loader` | `minecraftVersion`, `loader`, `loaderVersion` | `SavedInfo` | 桌面端提交加载器安装，`entityIds` 包含任务 ID |
| `preview_pack` | `path` | `PackPreviewInfo` | 读取本地 Modrinth 整合包，返回包名、游戏版本、加载器、建议安装父目录和十分钟有效的计划 |
| `confirm_pack` | `planId`, `name`, `directory` | `SavedInfo` | 在已存在的父目录下提交整合包安装，`entityIds` 包含任务 ID |

Modrinth 整合包计划绑定压缩包内容和设置修订。确认后创建 `installPack` 任务。对同一计划和目标重复确认会返回原任务 ID，安装失败或取消后可重新预览并提交。后端在目标父目录暂存游戏与客户端文件，安装成功后将 `directory/name/.minecraft` 登记为独立游戏目录。通过 `list_tasks` 获取任务结果和实例 ID，通过 `list_all_instances` 查找新实例。选择新游戏目录后可使用现有实例启动接口。已有同名目录会返回 `CONFLICT`。第一版下载客户端必需文件，跳过可选和服务端专用文件。

原版任务通过 `list_tasks` 返回按文件计数的进度。文件下载遇到连接失败、超时、响应中断或服务器临时错误时最多重试两次。暂停与取消在当前一批文件处理结束后生效。安装完成后，当前目录仍为任务目标时会刷新实例清单。已有同名实例会返回 `CONFLICT`。任务暂存于当前运行期，重新提交时会复用已经校验过的公共文件。

NeoForge 安装复用原版安装与 Java 选择。安装器下载后校验官方 SHA-1，并在独立临时目录运行官方客户端安装命令。`runningInstaller` 阶段可以取消子进程。完成后将依赖和 `neoforge-<loaderVersion>` 版本发布到当前游戏目录并刷新实例清单。Minecraft 1.20.1 的旧版 NeoForge 使用独立 Forge 包，当前不提供。Maven 清单不可用时，NeoForge 版本列表为空。Forge 使用官方 Maven 索引和无界面客户端安装器，范围为 1.20.1 起的正式版。Fabric 和 Quilt 使用官方 Meta API 提供的继承版本与 Maven 库。加载器安装复用原版下载、文件校验、任务状态和实例刷新。浏览器演示继续从演示数据读取加载器。

Modrinth 模组搜索直接按关键词、游戏版本和加载器筛选，列表只返回项目摘要。原版实例可以按游戏版本浏览。读取 `modrinth:` 项目的版本时，直接向 Modrinth 查询。启动时设置 `MCUG_MOD_INDEX=mcmod` 可切换到独立的 MC 百科目录模块。该模块只读取 Java 版目录首页，成功响应复用五分钟，失败响应复用一分钟。读取 `mcmod:` 项目的版本时，根据词条的来源链接选择平台，优先使用 Modrinth。词条提供 CurseForge 链接且配置了 `MCUG_CURSEFORGE_API_KEY` 时可通过 CurseForge 查文件。

只有平台提供下载地址及 SHA-1 的 JAR 才会进入版本列表。实例模式要求显式传入 `instanceId`，后端校验目标实例并发布到其 `<gameDir>/mods`；`path` 仅对 `mode=local` 生效。未传入或无效 `instanceId` 返回 `VALIDATION_ERROR`，实例或版本不存在返回 `NOT_FOUND`，过期令牌返回 `PLAN_EXPIRED`，同名文件返回 `CONFLICT`，同目标的任务已排队或运行时返回 `BUSY`。任务先暂存并校验大小和 SHA-1，再发布到与启动共用的 `<gameDir>/mods`。发布时出现同名文件会让任务以 `CONFLICT` 失败。网络或文件失败通过任务状态报告 `NETWORK_ERROR` 或 `IO_ERROR`。提交结果的 `changed` 包含 `tasks` 和目标 `instanceMods`，成功任务的 `result.changed` 也包含目标 `instanceMods`。目录模式继续复用已有并通过校验的目标文件。

### 实例维护

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `preview_uninstall` | `instanceId` | `UninstallPreviewInfo` | 生成绑定实例修订号、十分钟有效的计划 |
| `apply_uninstall` | `planId` | `SavedInfo` | 原生确认并复核计划后，移至游戏目录下的 `.mcugl-trash` |
| `clone_instance` | `instanceId`, `displayName`, `saves?`, `servers?` | `SavedInfo` | 克隆实例 |
| `export_instance` | `instanceId`, `path`, `servers?`, `saves?` | `SavedInfo` | 导出整合包 |
| `check_updates` | `instanceId` | `ContentUpdatesInfo` | 检查内容更新，桌面端返回 `UNSUPPORTED` |
| `preview_updates` | `checkId`, `projects?` | `ContentUpdatePreviewInfo` | 生成更新计划；桌面端返回 `UNSUPPORTED` |
| `apply_updates` | `planId` | `SavedInfo` | 按计划执行更新；桌面端返回 `UNSUPPORTED` |
| `toggle_mod` | `instanceId`, `modId`, `enabled` | `SavedInfo` | 按扫描返回的模组 ID 在 `.jar` 与 `.jar.disabled` 之间重命名，返回刷新键和操作后 ID |
| `delete_mod` | `instanceId`, `modId` | `SavedInfo` | 删除磁盘文件，返回刷新键和已删除的 ID |
| `read_launch_options` | `instanceId`, `requestId?` | `LaunchOptionsInfo` | 返回实例覆盖或当前全局默认值。继承时 `inherited=true` |
| `save_launch_options` | `token`, `instanceId`, `displayName`, `settings`, `inherit?` | `SavedInfo` | 保存整个实例覆盖，或在 `inherit=true` 时删除覆盖。返回 `instanceLaunchSettings(instanceId)` 刷新键 |

查询和管理均要求实例已登记且版本目录存在。缺少 `mods/` 视为空列表，扫描时读取 JAR 元数据，无法读取时使用文件名。同一文件名的 ID 在重复扫描中保持稳定，重命名后的 ID 随 `SavedInfo.entityIds` 返回。重复设置当前启用状态成功。无效 ID 或不安全路径返回 `VALIDATION_ERROR`，实例或目标文件不存在返回 `NOT_FOUND`，切换目的文件已存在返回 `CONFLICT`，其他文件系统错误返回 `IO_ERROR`。成功的磁盘变更更新 `instanceMods` 修订号。读取刷新后的资源快照时重新扫描磁盘。

实例启动选项保存到 `<config_dir>/launch-options.json`，与 `mcuglauncher.conf.json` 同目录。覆盖以实例 ID 为键，使用同目录临时文件原子替换。文件缺失、无法读取或损坏时，读取和游戏启动沿用全局默认。读取返回稳定的 `launch-{instanceId}` 令牌，回显 `requestId`（省略时使用实例 ID），并优先使用实例清单中的显示名。显示名随启动设置保存，继承全局设置仍保留显示名。修改显示名不改变实例目录或 ID。

保存要求实例存在且令牌匹配。空实例 ID、令牌错误、数值越界和 JVM 参数引号未闭合返回 `VALIDATION_ERROR`，实例不存在返回 `NOT_FOUND`，读写失败返回 `IO_ERROR`。省略 `inherit` 等同于 `false`。启用继承时仅删除该实例的覆盖，全局配置独立保存。

`launch_game` 使用有效设置选择 Java、配置最大堆内存和窗口尺寸，以及追加 JVM 参数。启用全屏时传入 `--fullscreen`。启用自动中文时更新游戏目录的 `options.txt` 语言项，关闭时沿用该文件当前的语言。同游戏目录的实例共用此文件。非空 `server` 启动时传入旧版 `--server`（指定端口时另传 `--port`）或新版 `--quickPlayMultiplayer`。`windowTitle` 与 `autoMemory` 可保存和读取，运行时分别沿用游戏原标题和指定的 `ramMb`。

### 社区

| 命令 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `get_community` | — | `ResourceSnapshot<CommunityData>` | 公告/推荐/语录 |
| `refresh_community` | — | `ResourceSnapshot<CommunityData>` | 刷新社区内容 |
| `save_recommendations` | `items` | `SavedInfo` | 保存推荐列表，推送 `community` |

## 3. 事件（可选，当前前端不使用）

后端可以继续 `emit` 以下事件作为推送优化；前端不订阅，删除这些 `emit` 不影响 UI。

| 事件 | 载荷 | 触发时机 |
| --- | --- | --- |
| `launcher://tasks` | `TaskInfo[]` | 任务队列变化 |
| `launcher://community` | `CommunityData` | 社区内容刷新或推荐被修改 |
| `launcher://avatar` | `AvatarInfo` | 账号切换或皮肤变更 |

### 本地实例文件范围与恢复

- 克隆生成隔离实例，更新版本 JSON 的 ID 和同名 JAR，并复制启动设置。导出生成 `versions/<版本名>/` 结构的 ZIP，拒绝覆盖已有文件。ZIP 不含共享依赖库、资源索引或独立的父版本，导入环境需要具备相应依赖。
- 复制范围包括版本 JSON、同名 JAR、模组、配置、资源包、光影、脚本和游戏选项。`saves` 与 `servers` 分别控制世界和 `servers.dat`，默认关闭。分享前请检查模组配置和存档中的个人信息。
- 卸载需要十分钟内有效的预览计划和原生确认。内核复核实例修订号、版本 JSON 摘要和其他版本的继承或 JAR 依赖。只移动目标版本目录，保留共享游戏目录。手动恢复时关闭启动器，把 `.mcugl-trash/removed-*/<版本名>` 移回同一游戏目录下的 `versions/`，确保目标不存在，再重启启动器。单独存储的启动设置和显示名需要重新配置。

## 4. 内核与演示模式

桌面端由 `state::Backend::open` 创建 `runtime::Data`，加载真实配置、账号和本地实例。任务和游戏会话从空状态开始。配置目录的 `servers.json`、`bookmarks.json` 和 `recommendations.json` 分别保存服务器、内容收藏和本地推荐。社区刷新读取本地快照。内容搜索仅支持 Mod，未接入的分类或加载器返回 `UNSUPPORTED`。

1. 演示数据和模拟命令放在 `src/demo/`，由 Vite 的 `demo` 模式加载。
2. 按领域逐个替换 `src-tauri/src/commands/*.rs` 中的命令实现，保持命令名、参数名与返回类型不变；
3. 不需要实现任何事件；前端在写命令返回后会重新调用查询命令；
4. 长任务使用队列执行，`list_tasks` 返回最新进度；前端全局每 3 秒同步任务、游戏和启动器状态，窗口重新获得焦点时同步；
5. 若确需修改契约，同时更新本文件、`src/api/commands/*`、`src/types/launcher.ts` 与 `src-tauri/src/model.rs`。

## 5. 演示后端之外的原生适配

Rust 侧已接入原生路径选择器。各选择命令返回选中的本地路径字符串，取消时返回 `null`。`pick_file` 和 `pick_folder` 接受可选的 `title` 和 `defaultDirectory`。`pick_save` 接受可选的 `title`、`defaultPath` 和 `filters`（`{ name, extensions }[]`，扩展名不带点）。`defaultPath` 可填写建议文件名或带目录的文件路径。游戏目录登记由 `save_settings` 负责。

| 命令 / 插件 | 用途 |
| --- | --- |
| `pick_file` | 选择 Java、皮肤、整合包、本地导入文件 |
| `pick_folder` | 在桌面端选择游戏目录、下载目录 |
| `pick_save` | 选择整合包等文件的保存位置 |
| `open_folder` | 在桌面端打开对应本地目录（`root`/`config`/`mods`/`saves`/`screenshots`/`version`） |
