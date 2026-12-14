# 外置账号启动与 authlib-injector

## 账号和启动参数

- Yggdrasil 密码登录、角色选择后的登录和 OAuth 设备码登录共用账号保存逻辑。外置账号在 `accounts.json` 中保存规范化的 `apiUrl`，`sourceId` 仍为该地址的 SHA-256，现有账号 ID 格式保持一致。
- 旧账号记录可继续读取。缺少地址时，`launch_game` 和 `launch_to_server` 都返回 `AUTH_REQUIRED`，提示“请重新登录该外置账号”。启动还会核对地址的规范化形式与 `sourceId`。
- 启动准备从系统凭据库读取令牌，使用角色名、UUID、access token 和 `user_type=mojang` 构造游戏认证参数。client token 仍保存在凭据库，启动只使用 access token。缺失或格式无效的凭据会使准备任务失败。本次使用已保存的令牌，启动前未调用 validate 或 refresh。
- Java 收到一个 `-javaagent:<JAR 绝对路径>=<apiUrl>` 参数，位置在 `-cp` 之前。路径通过 `PathBuf` 和 `OsString` 传入，保留空格和中文。微软和离线账号走各自原有的认证流程。

## JAR 获取与校验

- 固定版本为 `1.2.7`，缓存位置为 `<config_dir>/authlib-injector/authlib-injector-1.2.7.jar`。[官方 GitHub Release 下载](https://github.com/yushijinhun/authlib-injector/releases/download/v1.2.7/authlib-injector-1.2.7.jar)
- 缓存和下载都校验精确大小 `344477` 字节与 SHA-256 `eaf14bc5acffc7d885bd5bd5942b99f36d6299302beae356b2fc5807fe42652b`。[发布元数据](https://api.github.com/repos/yushijinhun/authlib-injector/releases/tags/v1.2.7)
- 缓存缺失或无效时，从官方 HTTPS 地址下载。请求超时为 30 秒，下载最多读取 `344478` 字节以识别超长响应。内容先写入同目录临时文件，通过校验并同步到磁盘后才原子替换缓存。失败信息包含原因和缓存目标路径，并提示检查网络或手动放置官方 JAR。

## 修改文件

| 路径 | 修改 |
| --- | --- |
| `src-tauri/src/core/microsoft/store.rs`、`src-tauri/src/state.rs` | 兼容读取和保存 `apiUrl`，开放凭据与账号记录读取入口 |
| `src-tauri/src/commands/external_login.rs`、`src-tauri/src/core/external_auth/mod.rs`、`src-tauri/src/core/external_auth/session.rs` | 登录成功后把规范化来源地址写入外置账号，并复用来源 ID 计算 |
| `src-tauri/src/core/external_auth/launch.rs`、`src-tauri/src/core/external_auth/injector.rs` | 解析外置启动凭据、校验地址、下载和缓存 JAR、构造 agent 参数 |
| `src-tauri/src/commands/launch.rs`、`src-tauri/src/core/game_launch.rs` | 连接外置账号准备流程，在现代和旧版 JVM 参数中注入 agent |
| `docs/BACKEND_CONTRACT.md`、`docs/dcg/backend-progress.md`、本报告 | 记录契约、实现与验证结果 |

## 测试覆盖

测试使用临时目录、本地文件或注入的下载函数。覆盖 `apiUrl` 持久化、旧记录的重新登录提示、地址与账号来源不符、外置凭据解析、`mojang` 档案字段，以及现代和旧版 JVM 参数在空格与中文路径下的注入顺序。缓存测试覆盖本地文件安装、缓存命中、缺失时下载失败、临时文件清理、长度和摘要校验以及损坏缓存替换。

## 待实机验证

使用真实外置账号普通启动和直连进服，确认首次下载、第二次复用、认证与会话加入。验证含空格和中文的 Windows 配置路径能被目标 Java 实际加载，以及服务端拒绝过期令牌时的游戏提示。
