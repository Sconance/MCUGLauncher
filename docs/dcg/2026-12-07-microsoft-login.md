# 微软账号登录与 Minecraft 正版启动

本次改动基于 `tauri-feat/microsoft-login` 的 `849e526`。设备码、Xbox 令牌和档案交互参考本地 SJMCL，权益检查参考本地 PCL。

## 已接通

- 后端向 Microsoft `consumers` 端点申请设备码，使用公开客户端 ID `b2468fd2-7996-4f42-8857-5b65d834ef5c` 和 `XboxLive.signin offline_access`。优先返回 `verification_uri_complete`，缺少该字段时返回 `verification_uri`。弹窗同时提供设备码，支持在浏览器中手动粘贴。[Microsoft 设备码授权文档](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-device-code)
- 后端按服务端间隔轮询。授权待定继续等待，`slow_down` 后每次增加五秒，拒绝授权进入失败，设备码失效进入过期。取消会唤醒等待中的轮询，拦截后续令牌交换及账号提交。已发出的请求仍可能返回，HTTP 客户端设有超时。
- OAuth access token 经 XBL（`d=` RPS ticket）、XSTS（`uhs`）及 `XBL3.0` identity token 换取 Minecraft access token。随后查 `entitlements/mcstore` 和 Java 档案。空权益提示购买或 Game Pass 到期，档案 404 提示先创建角色。
- XSTS 将 `2148916227` 归为封禁，`2148916223` 与 SJMCL/PCL 使用的 `2148916233` 归为缺少 Xbox 档案，`2148916234` 归为未接受条款，`2148916235` 归为地区限制，`2148916238` 归为年龄或家庭限制。
- 前端沿用账号弹窗样式，展示设备码并提供复制和系统浏览器入口。每三秒查询一次会话。成功后选中新账号并刷新账号和头像，失败、取消、过期分别提示。关闭弹窗会取消进行中的会话。
- `launch_game` 与 `launch_to_server` 的共用后台流程获取 Minecraft access token，并以 Minecraft UUID、角色名和 `user_type = msa` 构造 `PlayerProfile`。Minecraft 令牌按服务端 `expires_in` 更新。每个账号的刷新串行执行，等候中的成功启动复用已刷新令牌，微软返回轮换 refresh token 时先更新系统凭据。

## 命令与契约

| 命令 | 桌面端语义 |
| --- | --- |
| `start_login` | 申请设备码，返回 `awaitingAuthorization { authSessionId, authorizationUrl, userCode }` 并启动后台轮询。 |
| `get_login_session` | 查询当前状态。单档案自动保存并返回 `succeeded { authSessionId, accountId }`。认证错误以 `failed` 和结构化错误返回。 |
| `select_login_profile` | 保留多档案接口及可选 `profileId`。微软单档案自动选定，已完成会话支持按账号 ID 或档案 UUID 确认，也可省略档案 ID。 |
| `cancel_login` | 结束进行中的会话，返回 `cancelled`。对已完成会话返回原终态。 |
| `forget_account` | 移除账号记录与系统凭据，清理当前账号选择，并更新账号及概览修订号。 |

`accounts.schema.json` 为 `awaitingAuthorization` 增加必填的 `userCode`。TypeScript DTO 通过 `npm run dto:generate` 重生成，Rust 通过 Typify 在编译期生成。

## 凭据和持久化

`keyring` 3.6.3 在 Windows 使用 Credential Manager，在 macOS 使用 Keychain，在 Linux 使用 Secret Service。refresh token 与包含过期时间的 Minecraft access token 使用独立凭据条目。账号 JSON 仅保存 `id`、`kind`、`player`、`uuid`，位于 `mcuglauncher.conf.json` 同目录的 `microsoft-accounts.json`。启动恢复保存的账号和有效的当前选择。原有桌面演示微软条目由真实记录取代。

账号 JSON 使用同目录临时文件原子替换。删除时先准备新列表，再清理凭据并提交列表更新。如果列表替换失败，尝试恢复 refresh token，以便下次启动可重新取得 Minecraft token。系统凭据库和文件系统是独立存储，突然退出无法跨二者原子提交。游戏崩溃摘要在传给前端前会遮盖当前 Minecraft token。

## 实际验证

在 Windows 按指定环境设置 Cargo 路径、两个 debug profile、`CC_PREFER_CLANG_CL_OVER_MSVC` 及工作区 `.tmp`，最终一轮依次执行以下命令。

| 命令 | 退出码 | 结果 |
| --- | ---: | --- |
| `cargo fmt --all -- --check` | 0 | 格式通过。 |
| `cargo clippy --all-targets -- -D warnings` | 0 | 严格 lint 通过。 |
| `cargo test` | 0 | 131 项通过，0 项失败。 |
| `npm run dto:generate` | 0 | 生成 `src/types/generated.ts`。 |
| `npm run build` | 0 | TypeScript 与 Vite 生产构建通过，Vite 提示主包超过 500 kB。 |

`keyring` 依赖已下载并通过 Windows 构建。开发过程中修正了首次 Clippy 发现的生成 DTO 错误类型转换，以及测试中 XSTS 数字字面量的类型推断问题。新增测试覆盖设备码响应与 OAuth 错误、XBL/XSTS/Minecraft JSON 解析、XSTS 分类、令牌到期、八路并发刷新复用、会话取消与终态、元数据持久化及重启后的账号恢复。登录单测使用合成响应和凭据，未请求真实微软服务。

## 待实机验证

需要在桌面端用具备 Minecraft Java 权益的真实账号完成浏览器授权，检查设备码交互、Windows 凭据库实际读写、重启恢复、过期刷新、忘记账号清理，以及正版 Minecraft 进程启动和联网。macOS Keychain 与 Linux Secret Service 的原生运行同样待验证。MUA 登录仍待接通。

## 文件清单

| 范围 | 文件 |
| --- | --- |
| 新增 Microsoft 核心 | `src-tauri/src/core/microsoft/{mod,auth,xbox,session,store}.rs` |
| Tauri 命令与启动 | `src-tauri/src/{commands/accounts,commands/kernel,commands/launch,core/game_launch,core/mod,model,state}.rs` |
| Rust 依赖 | `src-tauri/Cargo.toml`、`src-tauri/Cargo.lock` |
| 契约与前端 | `schemas/accounts.schema.json`、`src/types/generated.ts`、`src/api/commands/accounts.ts`、`src/pages/AccountPage.tsx`、`src/pages/home/launchFeedback.ts` |
| 文档 | `docs/BACKEND_CONTRACT.md`、`docs/dcg/backend-progress.md`、本报告 |
