# 服务器探测、直连启动与系统命令

更新日期 2026-12-06。基于 `tauri` 分支的 `b885498`（含已合并的 PR #31）。

本轮把 7 个此前返回 `UNSUPPORTED` 的命令接通，`DEMO_UNSUPPORTED` 从 **19 项降到 12 项**。
`cargo test --lib` 在 Windows + Rust 1.100.1 stable-msvc 实测 **105 passed / 0 failed**。

> **关于 `launch_to_server` 的说明**：PR #31 已经在 `core::game_launch` 里实现了
> 服务器参数的拼装（`--quickPlayMultiplayer` / `--server` + `--port`，带测试）。
> 本轮**没有重复实现**，只把命令接上去——`launch_to_server` 与 `launch_game`
> 共用同一条编排，唯一的差别是覆盖 `LaunchSettings.server`。

## 接通的命令

| 命令 | 实现位置 | 说明 |
| --- | --- | --- |
| `ping_server` | `core::server_ping`（新增） | Server List Ping，纯 std |
| `launch_to_server` | `commands::launch` | 复用 `launch_game` 的编排 |
| `set_offline_skin` | `commands::implementation` | 校验 + 复制到数据目录 |
| `test_data_source` | `core::data_source_probe`（新增） | http 纯 std，https 走 `reqwest` |
| `reset_window` | `commands::implementation` | 只调窗口，不改游戏分辨率 |
| `open_folder` | `commands::implementation` | 复用 `tauri-plugin-opener` |
| `verify_key` | `commands::implementation` | 对齐旧 Avalonia 版语义 |

## 1. `core::server_ping`

自己实现 VarInt 编解码与 status 握手，只依赖标准库。

**关键语义决定：服务器不可达不算命令失败。** DNS 失败、拒绝连接、超时都返回
`online = false` 并把原因写进 `error`——首页列表需要显示「离线 + 原因」，
而不是弹一个失败对话框。只有地址写法不合法（空主机名、端口越界、
未加方括号的 IPv6、端口 0）才返回 `ValidationError`。

几个刻意的实现选择：

- **超时是总预算，不是每个地址一份**。双栈主机名会解析出多个地址，
  如果每个都单独给满额超时，最坏情况会翻倍，而首页是并发 ping 多个服务器的。
- **包体长度必须与实际内容一致**。声明 `length` 后不核对实际读取字节数的话，
  恶意端可以声明 `length = 1` 然后随便发。用 `CountingReader` 校验。
- **能解析成 JSON 不等于就是 MC 服务器**。`{}`、`null`、`123`、`[]` 都不该
  显示成「在线 · 0/0」，因此要求顶层是对象且含 `version` 或 `description`。
- **VarInt 第 5 个字节高 4 位必须为 0**。否则 `FF FF FF FF 7F` 这种畸形编码
  会被接受，左移后高位被截断，解出一个看似合法其实错误的值。
  （注：左移本身不会 panic——Rust 只检查位移量是否 ≥ 位宽，不检查值溢出。）
- **包长上限 32 KiB**。真实 status 响应远小于此；1 MiB 的上限会让恶意服务端
  让进程一次分配 1 MiB。

## 2. `launch_to_server`

把 `launch_game` 的主体抽成 `start_launch(…, server: Option<&str>)`，
两个命令共用同一条校验 / 会话登记 / 后台线程链路。

`server` 为 `Some` 时覆盖实例设置里的服务器地址；参数拼装交给
`core::game_launch`：

- **1.20+**：`--quickPlayMultiplayer host:port`，跳过主菜单直接进服
- **更早版本**：`--server host --port port`，只预填多人列表

地址只做非空校验。端口不合法时 `game_launch` 会退回 `--server <整串>`，
让客户端自己报错——比在启动器里猜更可靠，但错误信息不如前置校验友好。

## 3. `core::data_source_probe`

探测只取响应头（`HEAD`），不解析正文——公告是 Markdown、其余是 JSON，
格式由各自的读取路径负责。

- `http://`：纯 std，建立 TCP 连接后发 `HEAD`，读状态行
- `https://`：需要 TLS，交给项目统一的 `reqwest` 客户端，只取状态码
- 状态码翻译成人话（`404 → 地址不存在`、`429 → 请求过于频繁`、`5xx → 服务端错误`）

几个边界：`http://host?x=1` 的路径要补成 `/?x=1`（否则请求行非法，
服务器回 400，合法 URL 被判失败）；`host:80:90` 这种多冒号地址要拒绝
（与 `server_ping::split_address` 一致）；端口 0 也要拒绝。

## 4. `open_folder`

复用**已注册但一直没被使用**的 `tauri-plugin-opener`。

**目录归属容易搞错**：`mods` / `saves` / `screenshots` 都在**游戏根目录**下，
不在实例目录里——`core::game_launch` 把 `game_directory` 设成 `options.root`，
`core::instance_mods::game_dir` 也是从 `versions/<name>` 反推出 root。
只有 `version` 是实例自己的目录。拼成 `instance/mods` 会指向一个永远为空的目录。

实例路径从 `instance.id` 的 `local:` 前缀取绝对路径，不用 `name`——
`name` 是显示名，用户改过之后就和目录名不一致了。

**游戏目录为空时必须在拼接之前拦住**：`Path::new("").join("mods")` 得到的是
相对路径 `"mods"` 而不是空串，只判拼接结果的空串根本拦不住，
`create_dir_all` 会在进程当前工作目录下真的建出 `mods`。现在判 `root` 本身，
并再加一道 `!path.is_absolute()` 兜底。

目录不存在时先创建再打开——「打开存档文件夹」在没有存档时也该给出可用目录。

## 5. `reset_window`

**只动启动器窗口，不碰 `config.width/height`。** 这两个字段是**游戏**分辨率
（`commands::launch` 把它们映射成 `resolution_width/height`），
重置启动器窗口时改写它们会把用户的游戏分辨率一起改掉。

启动器窗口的默认尺寸是 `lib.rs` 建窗时硬编码的 `1000×600`，这里与之保持一致。

主窗口 label 形如 `main-<generation>-<index>`，因此按前缀匹配取第一个，
而不是硬编码 `"main"`。为此把 `lib.rs` 的 `MAIN_LABEL` 从私有改成 `pub(crate)`。
应用尺寸前先 `unmaximize()`，否则 `set_size` 在最大化窗口上没有可见效果。

## 6. `verify_key`

语义与旧 Avalonia 版 `CommunityCommands.VerifyKey` 对齐：

- 先做格式校验（≥ 8 字符），不合格直接判负，不写配置
- 只接受 `admin` / `community` 两个角色；其它值返回校验失败
  （之前用 `if role == "admin" { … } else { … }`，`"Admin"`、`""` 都会
  静默写进 community_key 并报成功）
- `admin`：本机还没有密钥时本次输入即成为密钥；已有密钥时必须完全一致
- `community`：直接记录为社区身份密钥（不参与鉴权，只用于署名）

`LauncherConfig` 新增 `community_key` / `admin_key`，都用 `#[serde(default)]`，
旧配置文件读取不受影响。

`has_community_key` / `has_admin_key` 原本在演示数据里写死 `true`，
`Backend::open` 从不按 config 重算——全新安装（一个密钥都没有）也会报告
「已设置」。现在启动时按配置重算。

## 7. `set_offline_skin`

校验 → 复制到数据目录 → 写配置 → 返回新的 `AvatarInfo`。

- **校验**：PNG 签名、IHDR 尺寸（宽度是 64 的整数倍且 ≤ 1024，高度等于宽度
  或宽度的一半）、体积 ≤ 2 MB
- **复制到 `<data>/skins/offline-skin.png`**：用户之后移动或删除原文件，
  皮肤仍然有效。写临时文件再原子 rename，避免中途失败毁掉上一张皮肤
- **返回 `AvatarInfo`**：前端可直接替换头像，不必再调 `read_avatar`

**边界：这个皮肤只影响启动器界面，不会注入游戏客户端。** 原版客户端在离线
模式下固定使用 `Steve` / `Alex`，要让皮肤进游戏需要额外写资源包或启动器侧
的皮肤注入，是独立的一块工作。

`validate_skin_png` 只校验 PNG 签名与 IHDR 尺寸，不校验之后的 chunk 结构
（CRC、是否被截断）。被截断的 PNG 会通过校验，然后在 `data:` URL 渲染时失败
并退回占位图。要严格校验需要引入完整的 PNG 解码器，与这个命令的职责不匹配。

## 顺带修掉的前端 bug

`src/pages/discover/BookmarksSection.tsx` 的 `startInstall` 调用
`queueContentVersion(token, versionId, "instance")` 时没有传 `instanceId`，
后端会返回 `VALIDATION_ERROR`（这个 bug 记录在 `remaining-work.md` 里）。

现在从 `overview.selectedInstanceId` 解析目标实例并显式传入，
找不到实例时给出明确提示。成功提示也改成「已提交到 <实例名>」。

## 测试

```
cargo test --lib   → 105 passed / 0 failed
```

本轮新增 33 项：

| 模块 | 数量 | 覆盖 |
| --- | --- | --- |
| `core::server_ping` | 19 | VarInt（含 32 位溢出与超长）、地址（含 IPv6 与端口 0）、MOTD、status、非 status 载荷、端到端假服务端、超大包长、包体长度不符、超时总预算 |
| `core::data_source_probe` | 15 | URL 解析（含多冒号与端口 0）、状态码、Host 头、userinfo/fragment、端到端、失败路径 |
| `commands::implementation` | 5 | 皮肤 PNG 校验（含荒谬高度不溢出）、空 root 拼接 |
| `commands::kernel` | 1 | 新接通的 7 个命令不再出现在 `DEMO_UNSUPPORTED` |

关键回归测试做过**反证**：把修复退回旧实现后会失败，说明测试确实能抓到问题。

## 未覆盖

- **真实游戏直连未实机验证**：需要真实的实例、Java 与服务器。
- **真实服务器 ping 未联调**：只对本地假服务端与拒绝连接的端口验证过。
- **HTTPS 数据源探测**只验证了代码路径，没有对真实 URL 跑过。
- **`open_folder` 的 mods 路径是从代码推断的**，没有在真实 MC 实例上点开确认。
- **离线皮肤不进游戏**：见第 7 节。
- **前端文案与后端不一致**：`AppearanceSettings.tsx` 写「1200 × 780」，
  后端默认 `1000 × 600`。文案修正不在本轮范围。
- **`launcher://` 事件没有消费方**：前端靠窗口聚焦时的 `refreshState()` 同步，
  不监听任何 `launcher://` 事件。
- **`read_avatar` 每次都重读并 base64 编码皮肤**：最坏 2 MB 磁盘读 +
  2.7 MB 字符串序列化，且在持有全局 `data` 锁时执行。属性能问题，未做缓存。
- `open_folder` 在无桌面环境（CI）下会失败，这是 `tauri-plugin-opener` 的行为。
