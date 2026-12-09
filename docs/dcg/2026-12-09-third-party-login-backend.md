# 通用第三方登录后端实现报告

日期为 2026-12-09。后端模块已实现，尚未接入命令注册。当前内核方法表仍为 72 项。

## 代码与存储

| 文件 | 职责 |
| --- | --- |
| `src-tauri/src/core/mod.rs` | 声明独立模块 |
| `src-tauri/src/core/external_auth/mod.rs` | 共享令牌、角色和错误模型，URL 校验与 HTTP 客户端配置 |
| `src-tauri/src/core/external_auth/store.rs` | 来源模型和配置文件 CRUD |
| `src-tauri/src/core/external_auth/yggdrasil.rs` | 密码登录、刷新、验证、角色查询 |
| `src-tauri/src/core/external_auth/oauth.rs` | 设备授权、轮询状态和刷新 |
| `src-tauri/src/core/external_auth/commands.rs` | 供后续封装为 Tauri 命令的 Rust 逻辑函数 |
| `src-tauri/src/core/external_auth/tests.rs` | 存储、URL、协议解析与错误映射测试 |
| `src-tauri/Cargo.toml`、`src-tauri/Cargo.lock` | 直接依赖 UUID v4 用于本地来源 ID 和 Yggdrasil client token |

来源记录的 Rust 类型为 `ThirdPartySource`，包含 `id`、`name`、`api_url`、`auth_type` 和 `preset`。配置目录下的 `login-sources.json` 以 `schemaVersion: 1` 和 `sources` 保存记录。字段以 camelCase 写入，`authType` 为 `yggdrasil` 或 `oauth`。名称去掉首尾空白后必须非空。认证根地址仅接受 HTTP 或 HTTPS，优先配置 HTTPS，保留基础路径并移除末尾斜杠。URL 中的用户信息、查询参数和片段均拒绝。更新来源时 UUID 保持稳定。

OAuth 连接预设直接写在来源记录中：

| JSON 字段 | 用途 |
| --- | --- |
| `clientId` | OAuth 客户端标识，去掉首尾空白后必须非空 |
| `scope` | 请求的 OAuth 权限范围，缺省时省略表单中的 `scope` |
| `deviceCodePath` | 设备授权端点相对路径，默认为 `device_authorization` |
| `tokenPath` | 令牌端点相对路径，默认为 `token` |

端点路径追加到来源的 API 基础路径，允许一个前导斜杠。路径仅允许 ASCII 字母、数字和 `/-._~`，且拒绝空段、`.` 和 `..` 路径段。Yggdrasil 继续使用现有的认证端点。

四个预设字段均可省略，读取旧版记录时默认缺省，写回时省略缺省字段，因此沿用 `schemaVersion: 1`。文件缺失时返回空列表。未知版本、无效记录（包括非法预设）或重复 ID 返回 `InvalidStore`。进程内的修改串行执行，临时文件在同一目录写入并同步后通过 `NamedTempFile::persist` 原子替换。

添加和更新函数接收可选的 `SourcePresetInput`。更新省略该参数时保留原预设，传入对象时替换整组预设，传入空对象可以清除。OAuth 启动时按字段优先使用调用方的 `OAuthOptions`，再读取来源预设，最后使用表中的默认行为。客户端标识缺少通用默认值，调用方与来源均未提供时返回 `InvalidInput`。

## 协议行为

- Yggdrasil 发送 Minecraft agent、`clientToken` 和 `requestUser`。客户端验证响应中的 `clientToken`，并分别保留已选角色和候选列表。空角色列表也可表示为登录结果。刷新可绑定指定角色，验证以 204 为有效、403 为无效。普通 HTTP 请求区分 403、429、5xx、网络和解析错误。
- 角色查询包含需求指定的 `GET /api/profiles/minecraft`、规范定义的 `POST /api/profiles/minecraft` 按名称批量查询，以及 `GET /sessionserver/session/minecraft/profile/{uuid}?unsigned=false`。最后一项保留属性及签名字段，204 返回空结果。[Yggdrasil 服务端技术规范](https://yushijinhun.github.io/authlib-injector/en/yggdrasil-server-technical-specification.html)
- OAuth 使用表单提交设备授权和令牌请求。默认端点为 `device_authorization` 和 `token`，自定义路径追加在来源基础路径下。轮询受设备码有效期和服务端间隔控制，默认 5 秒。收到 `slow_down` 后持续增加 5 秒，网络失败后延长间隔，拒绝和过期结束会话。刷新响应省略 refresh token 时沿用旧值，返回新值时采用新值。[RFC 8628](https://datatracker.ietf.org/doc/html/rfc8628)
- 两种协议共享 `LoginResult`。通用 OAuth 设备授权只提供 OAuth 令牌，角色列表为空，Minecraft 角色由后续服务商适配提供。HTTP 客户端禁用重定向。

## 待注册的入口

| Rust 入口 | 行为 |
| --- | --- |
| `list_third_party_sources` | 读取指定配置目录的来源 |
| `add_third_party_source` | 校验并持久化新来源 |
| `update_third_party_source` | 更新名称和／或认证根地址 |
| `remove_third_party_source` | 按 ID 删除来源 |
| `start_third_party_login` | 按来源类型执行密码认证或返回内存设备会话 |
| `poll_third_party_login` | 推进 OAuth 设备会话并返回等待时间、令牌或错误 |

## 测试与未覆盖项

使用 `TempDir` 覆盖缺失文件、配置目录创建、CRUD、磁盘重读、ID 稳定、非法名称／URL／类型、版本校验、无效数据保留、替换后暂存文件清理和进程内并发修改。预设测试覆盖保存、重读、替换、清除、旧文件兼容，以及对非法路径和空客户端标识的拒绝。协议测试覆盖 Yggdrasil 已选角色、候选角色、空角色和错误码，以及 OAuth 设备码、轮询响应、间隔变化、终止状态和令牌刷新。OAuth 构造测试检查预设、调用方覆盖和默认端点的解析结果。测试使用内存响应样本，无真实 HTTP 请求。

待验证的范围包括认证服务商实机兼容性、应用进程之间的并发配置修改、断电恢复、前端和游戏端到端流程，以及 OAuth 服务商的 Minecraft 令牌和角色适配。

## 验证结果

`cargo fmt --all -- --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 和 `cargo test --all-targets` 均通过。Rust 单元测试 147 项通过，其中 8 项属于本模块。`npm run sdk:check` 确认 SDK 与内核方法表 72 项一致。`npm run build`、`npm run dto:check` 和 `npm run frontend:audit` 也通过。执行 `dto:check` 时，脚本内部运行了 `git diff`，生成的 TypeScript DTO 无内容差异。

## 后续接入清单

1. 确定命令 DTO、错误映射、配置目录解析和设备会话管理。前端只接收用户需要的设备授权信息，内部设备码留在后端会话中。
2. 将命令注册到 `src-tauri/src/lib.rs` 的 `generate_handler!` 与 `src-tauri/src/commands/kernel.rs` 的 `METHODS`，更新方法数断言并补齐演示后端分支。
3. 同步发布 `mcugl-buildtool` 的 SDK 和 buildtool，更新 SDK 依赖、方法表、模板与构建测试。前端通过 SDK 增加来源维护、密码登录、设备授权和角色选择入口。
4. 将第三方账号与来源和角色关联，通过凭据存储保存令牌，并处理 OAuth 服务商的 Minecraft 角色和游戏令牌。
5. 为 Yggdrasil 启动流程准备和校验 authlib-injector JAR，注入 `-javaagent:<jar>=<api_url>` 和对应角色的启动参数，再验证启动、刷新和联机流程。[authlib-injector 启动器技术规范](https://yushijinhun.github.io/authlib-injector/en/launcher-technical-specification.html)
