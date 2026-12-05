# 服务器探测、目录打开、密钥校验与离线皮肤

更新日期 2026-12-06，基于 `tauri` 分支的 `55b90565`。

本轮把 7 个此前返回 `UNSUPPORTED` 的命令接通，`DEMO_UNSUPPORTED` 从 **20 项降到 13 项**。
所有实现都经过 `cargo test --lib`（100 项通过，其中 34 项为本轮新增）验证。

## 接通的命令

| 命令 | 实现位置 | 说明 |
| --- | --- | --- |
| `ping_server` | `core::server_ping` | Server List Ping 协议，纯 std |
| `launch_to_server` | `commands::launch` | 与 `launch_game` 共用启动编排 |
| `test_data_source` | `core::data_source_probe` | http 走 std，https 走 `reqwest` |
| `open_folder` | `commands::implementation` | 复用 `tauri-plugin-opener` |
| `reset_window` | `commands::implementation` | 写配置 + 应用到主窗口 |
| `verify_key` | `commands::implementation` | 语义对齐旧 Avalonia 版 |
| `set_offline_skin` | `commands::implementation` | 校验 + 复制到数据目录 |

## 1. `core::server_ping`：服务器状态

只依赖标准库，自己实现 VarInt 编解码与 status 握手。协议参考
<https://wiki.vg/Server_List_Ping>。

**关键语义决定：服务器不可达不算命令失败。** DNS 失败、拒绝连接、超时都返回
`online = false` 并把原因写进 `error`——首页列表需要显示"离线 + 原因"，
而不是弹一个失败对话框。只有地址写法不合法（空主机名、端口越界、
未加方括号的 IPv6）才返回 `ValidationError`。

地址解析复用 `split_address`，因此"列表里能 ping 通的地址"与
`launch_to_server` 接受的地址是同一套规则，不会出现能 ping 不能连的情况。

MOTD 做了聊天组件扁平化：`description` 既可能是字符串，也可能是
`{text, extra: [...]}` 组件树（1.16+ 常见形式），两种都要能读。

测试覆盖：VarInt 往返、地址拆分（含 IPv6）、畸形地址拒绝、MOTD 扁平化、
完整/残缺 status 载荷、非法 JSON、**端到端假服务端握手**、拒绝连接、
非 MC 对端。

## 2. `launch_to_server`：直连启动

重构 `launch_game` 的主体重构为 `start_launch(…, server: Option<ServerTarget>)`，
两个命令共用同一条校验 / 会话登记 / 后台线程链路，避免复制粘贴。

服务器地址在命令入口就用 `ServerTarget::parse` 校验（复用 `split_address`），
格式不对立刻返回 `ValidationError`，不会等游戏启动到一半才炸。

启动参数按版本分流：

- **1.20 及以上**：`--quickPlayMultiplayer host:port`，跳过主菜单直接进服；
- **1.19 及更早**：`--server host --port port`，效果是预填多人列表
  （旧版客户端没有"直接进服"的启动参数，这是协议本身的限制，不是实现缺陷）；
- **版本号解析失败**（快照等）：保守退回旧参数，不猜。

参数追加在所有版本参数之后，因为客户端只认最后一次出现的值。

## 3. `core::data_source_probe`：数据源连通性

设置页需要给每个数据源地址一个"可用 / 失败 + 原因 + 耗时"的结论。
探测只取响应头（`HEAD`），不解析正文——公告是 Markdown、其余是 JSON，
格式由各自的读取路径负责。

- `http://`：纯 std，建立 TCP 连接后发 `HEAD`，读状态行；
- `https://`：需要 TLS，交给项目统一的 `reqwest` 客户端，只取状态码；
- 只接受 `http://` 与 `https://`，其它协议直接判负。

状态码会翻译成人话（`404 → 地址不存在`、`429 → 请求过于频繁`、
`5xx → 服务端错误`），设置页直接显示。

探测失败不是命令失败：`TestResultInfo::ok = false` 带原因，界面显示成
"失败 · 原因 · 耗时"。只有地址写法不合法才返回 `ValidationError`。

## 4. `open_folder`：打开目录

复用已有的 `tauri-plugin-opener`（`Cargo.toml` 与 `capabilities/default.json`
里本来就有，只是没有命令在用）。

支持的 `kind`：`root` / `config` / `saves` / `screenshots` / `version` / `mods`，
不认识的回退到游戏根目录。

**目录归属容易搞错**：`mods` / `saves` / `screenshots` 都在**游戏根目录**下，
不在实例目录里——`core::game_launch` 把 `game_directory` 设成 `options.root`，
`core::instance_mods::game_dir` 也是从 `versions/<name>` 反推出 root。
只有 `version` 是实例自己的目录。拼成 `instance/mods` 会指向一个永远为空的目录。

实例路径从 `instance.id` 的 `local:` 前缀取绝对路径，不用 `name`——
`name` 是显示名，用户改过之后就和目录名不一致了。

**目录不存在时先创建再打开**：点"打开存档文件夹"在没有存档时也应该给出
一个可用目录，而不是报错。游戏根目录为空（还没设置）时返回
`ValidationError`，提示先去设置里选目录。

## 5. `reset_window`：恢复默认窗口尺寸

**只动启动器窗口，不碰 `config.width/height`。** 这两个字段是**游戏**分辨率
（`commands::launch` 把它们映射成 `resolution_width/height`），
重置启动器窗口时改写它们会把用户的游戏分辨率一起改掉——这是审查阶段发现的
真实缺陷，最初实现就是错的。

启动器窗口的默认尺寸是 `lib.rs` 建窗时硬编码的 `1000×600`，这里与之保持一致。

主窗口 label 形如 `main-<generation>-<index>`，因此按前缀匹配取第一个，
而不是硬编码 `"main"`。为此把 `lib.rs` 的 `MAIN_LABEL` 从私有改成
`pub(crate)`。

应用尺寸前先 `unmaximize()`，否则 `set_size` 在最大化窗口上没有可见效果。

前端文案写的是「1200 × 780」，与后端的 `1000 × 600` 不一致；文案不在本轮
改动范围内，已在「未覆盖」里记下。

## 6. `verify_key`：社区 / 管理员密钥

语义与旧 Avalonia 版 `CommunityCommands.VerifyKey` 对齐：

- 先做格式校验（至少 8 个字符），不合格直接判负，不写配置；
- `admin`：本机还没有管理员密钥时，本次输入即成为密钥；
  已有密钥时必须完全一致，否则判负；
- `community`：直接记录为社区身份密钥（社区身份不参与鉴权，只用于署名）。

`LauncherConfig` 新增 `community_key` / `admin_key` 两个可选字段，
`has_community_key` / `has_admin_key` 随之更新，设置页据此显示"已设置"。
两个字段都用 `#[serde(default)]`，旧配置文件读取不受影响。

## 7. `set_offline_skin`：离线皮肤

只对离线账号生效：正版与 MUA 的皮肤来自认证站，不能在这里覆盖。

设置流程：校验 → 复制到数据目录 → 写配置 → 返回新的 `AvatarInfo`。

- **校验**：PNG 签名、IHDR 尺寸（宽度是 64 的整数倍且 ≤ 1024，高度等于宽度
  或宽度的一半）、体积 ≤ 2 MB。规则与 `PngSkinReader` 一致。
- **复制到数据目录**（`<data>/skins/offline-skin.png`）：用户之后移动或删除
  原文件，皮肤仍然有效。
- **返回 `AvatarInfo`**：前端可以直接替换头像，不必再调 `read_avatar`。
- 空 `path` 表示清除，退回默认头像。

`avatar_for_current` 现在会读 `config.offline_skin`，把 PNG 转成 `data:` URL
（前端 `<img>` 直接可用，不需要额外注册 URL scheme）。文件读不到时退回
内置占位图，不把错误抛给界面。

**边界：这个皮肤只影响启动器界面，不会注入游戏客户端。** 原版客户端在离线
模式下固定使用 `Steve` / `Alex`，要让皮肤进游戏需要额外写资源包或启动器侧
的皮肤注入（authlib-injector 或 `--uuid` 之外的方案）。本轮只做界面部分，
把「选好皮肤、启动器里能看到」这条链路打通；真正进游戏是独立的一块工作。

另外，`validate_skin_png` 只校验 PNG 签名与 IHDR 尺寸，不校验 IHDR 之后的
chunk 结构（CRC、是否被截断）。被截断的 PNG 会通过校验，然后在 `data:` URL
渲染时失败并退回占位图。要严格校验需要引入完整的 PNG 解码器，与
`set_offline_skin` 的职责不匹配，因此留作已知限制。

## 顺带修掉的前端 bug

`src/pages/discover/BookmarksSection.tsx` 的 `startInstall` 调用
`queueContentVersion(token, versionId, "instance")` 时没有传 `instanceId`，
后端会返回 `VALIDATION_ERROR`（这个 bug 记录在 `remaining-work.md` 里）。

现在从 `overview.selectedInstanceId` 解析出目标实例并显式传入，
找不到实例时给出明确提示而不是让用户看着失败。同时把成功提示改成
「已提交到 <实例名>」，让用户知道装到了哪里——按 `AGENTS.md` 的约定，
安装目标在提交时确定，后端不会读"用户当前选中的实例"来替换目标。

## 测试

```
cargo test --lib   → 109 passed / 0 failed
```

本轮新增 43 项：

| 模块 | 数量 | 覆盖 |
| --- | --- | --- |
| `core::server_ping` | 19 | VarInt（含 32 位溢出与超长）、地址（含 IPv6 与端口 0）、MOTD、status、非 status 载荷、端到端、超大包长、包体长度不符、超时总预算 |
| `core::data_source_probe` | 15 | URL 解析、状态码、Host 头、端到端、失败路径 |
| `core::game_launch` | 6 | 服务器地址解析、Quick Play 版本判定（含加载器实例名）、IPv6 方括号 |
| `commands::implementation` | 5 | 皮肤 PNG 校验（含荒谬高度不溢出） |
| `commands::kernel` | 1 | 新接通的命令不再出现在 `DEMO_UNSUPPORTED` |

前端 `pnpm run build`（含 `tsc`）通过。

## 未覆盖

- **真实游戏直连未实机验证**：需要真实的实例、Java 与服务器。
  `--quickPlayMultiplayer` 与 `--server` 两条分支都只做了参数级验证。
- **真实服务器 ping 未联调**：只对本地假服务端与拒绝连接的端口做了验证。
  真实服务器（Paper / Fabric / 代理）的 MOTD 变体需要实机确认。
- **HTTPS 数据源探测**只验证了代码路径，没有对真实 URL 跑过。
- **离线皮肤不进游戏**：见第 7 节，只影响启动器界面。
- `open_folder` 在无桌面环境（CI）下会失败，这是 `tauri-plugin-opener` 的
  行为，未做特殊处理。
- **前端文案与后端不一致**：`AppearanceSettings.tsx` 写「1200 × 780」，
  后端默认是 `1000 × 600`（与 `lib.rs` 的 `inner_size` 一致）。文案修正不在
  本轮范围内。
- **`launcher://` 事件没有消费方**：前端靠窗口聚焦时的 `refreshState()`
  同步，不监听任何 `launcher://` 事件。`EVENT_SETTINGS_CHANGED` /
  `EVENT_AVATAR` 目前发出但无人消费，是为将来预留的。
- **`read_avatar` 每次都重读并 base64 编码皮肤**：最坏 2 MB 磁盘读 + 2.7 MB
  字符串序列化，且在持有全局 `data` 锁时执行。皮肤不常变，但 `refreshState`
  会反复触发。属性能问题，未做缓存。
