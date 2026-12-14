# 内核方法变更同步规范（给 AI 助手）

你正在为 MCUG Launcher 团队工作。本文件规定：**只要内核方法发生变更，必须同步更新 GitHub 与 npm 上的 SDK 和 buildtool，四处缺一不可。** 执行任务时按本文的清单逐项完成并验证，不要只改其中一处就汇报完成。

## 什么时候触发本规范

出现以下任一情况，即触发全套同步流程：

- 新增、删除、重命名内核命令（Kernel API 方法）；
- 修改已有方法的参数、返回形状、DTO 字段（增删字段都算）；
- 方法的 capabilities 状态变化（`UNSUPPORTED` 变为已打通，或反之）；
- `apiVersion` 或协议标识变化。

纯后端内部实现修改、不触及方法表与契约的，不触发；但动手前先自查一遍，确认真的没动到契约，再继续。

## 背景（先理解再动手）

- 启动器前后端解耦，支持官方前端与第三方前端包（`.mcuglf`），双方走同一套 Kernel API v1（`mcugl.kernel/v1`，`apiVersion` 1.0.0 已冻结，v1 内只增不改）。
- 前端调用必须走 `@mcugl/frontpack-sdk`，`call()` 已收紧为 `KernelCommand` 类型；禁止直接调 `window.__TAURI_INTERNALS__.invoke` 绕过 SDK。
- 第三方前端靠 buildtool 生成，buildtool 内置的方法表（`shared/kernel-methods.json`）是它校验前端包兼容性的依据；方法表与内核不一致，第三方前端就会对不上。
- 启动器仓库根 `AGENTS.md` 已有约束：新增命令必须同步方法表 + SDK + 演示后端，否则 CI 失败。本文件在此基础上补齐 GitHub 与 npm 的发布同步。

## 四处同步清单

### 1. 启动器仓库 `Sconance/MCUGLauncher`（`tauri` 分支）

- [ ] 内核方法表（`METHODS`）增删改与命令注册一致；
- [ ] 演示后端（demo backend）同步实现或标注 `UNSUPPORTED`；
- [ ] 契约文档同步：`docs/KERNEL_API_V1.md`、`docs/BACKEND_CONTRACT.md`、`schemas/`（有涉及的都改）；
- [ ] 官方前端 `src/` 的调用签名对齐，入口按 `kernel_manifest` 的 capabilities 显隐，不写死启用；
- [ ] `sdk:check` 通过，Rust 测试通过。

### 2. SDK 仓库 `Lithic-Epoch-MCUG/mcugl-frontpack-sdk`（`@mcugl/frontpack-sdk`）

- [ ] `KernelCommand` 类型包含全部方法名，与内核方法表一一对应；
- [ ] 新增/变更方法的参数与返回 DTO 类型齐全并导出；
- [ ] `package.json` 版本号 bump（规则见下）；
- [ ] 构建通过（`tsc`），`dist/` 产物与源码一致；
- [ ] 提交推送到 GitHub（PR 或直推按仓库现有规矩），提交说明写清方法表从多少项变到多少项、增删了哪些方法。

### 3. buildtool 仓库 `Lithic-Epoch-MCUG/mcugl-frontpack-buildtool`（`@mcugl/frontpack-buildtool`）

- [ ] `shared/kernel-methods.json` 的 `methods` 与内核方法表完全一致（数量、名称），`apiVersion` 与内核一致；
- [ ] `package.json` 中对 `@mcugl/frontpack-sdk` 的依赖范围更新到新 SDK 版本；
- [ ] 模板（`templates/`）里用到的方法签名同步；
- [ ] `package.json` 版本号 bump；
- [ ] 提交推送到 GitHub，提交说明同上。

### 4. npm 发布

- [ ] 发布 `@mcugl/frontpack-sdk` 新版本；
- [ ] 发布 `@mcugl/frontpack-buildtool` 新版本；
- [ ] 发布前先 `npm publish --dry-run`，确认打包文件清单（`files` 字段）无误；
- [ ] 发布后打 git tag（`v<版本号>`）并推送，与 npm 版本、GitHub 上 `package.json` 的版本号三者一致；
- [ ] 用 `npm view @mcugl/frontpack-sdk version` 和 `npm view @mcugl/frontpack-buildtool version` 核对线上最新版。

## 执行顺序

1. 先改内核与启动器仓库内的一切（清单 1），跑通 `sdk:check` 与测试；
2. 再改 SDK 仓库（清单 2），构建验证后推送 GitHub；
3. 再改 buildtool 仓库（清单 3），核对方法表一致后推送 GitHub；
4. 发布 npm：先 SDK，后 buildtool（buildtool 依赖 SDK，顺序不能反）；
5. 最后回启动器仓库，把官方前端依赖的 SDK 版本更新到新发布版本，验证构建；
6. 合入顺序：**SDK 与 buildtool 先落 GitHub 并发布 npm，启动器引用新版本的改动后合入。** 禁止启动器先合入一个引用了尚未发布 SDK 版本的改动。

## 版本规则

- `apiVersion` 1.0.0 已冻结：v1 内只允许新增方法和新增可选字段；删除/重命名方法、改参数含义、改返回形状都属于破坏性变更，必须升 `apiVersion` 并单独评审，不许悄悄改。
- SDK 与 buildtool 目前在 0.x 阶段：每次方法表变更至少 bump patch（如 0.1.1 → 0.1.2）；破坏性变更 bump minor，并在提交说明与 changelog 中明确标注。
- SDK 与 buildtool 版本号尽量对齐发布；buildtool 依赖 SDK 使用 `^` 范围，每次 SDK 发新版时同步抬高依赖下限。
- 同一个版本号只能发布一次：发错了就 bump 新版本重发，禁止覆盖或试图撤回后重用同号。

## 红线（出现任一情况，停下来报告人类，不要自行绕过）

- **不许只改一处。** 内核方法变了，SDK、buildtool、npm 没跟上，视为任务未完成。
- **不许 npm 版本领先 GitHub。** 先推 GitHub 再发 npm。反例：2026-12-12 `@mcugl/frontpack-sdk` 0.1.2 已发布到 npm，但 SDK 的 GitHub 仓库仍停在 0.1.1（`2cd4e77`），别人从 GitHub 拉到的源码与 npm 上的包对不上，无法复现和审查。
- **不许 GitHub 版本领先 npm 后长期不发。** 合入引用新 SDK 的启动器改动前，npm 上必须已经有对应版本。
- 没有 npm 发布权限、或发布被拒绝时，停下来把状态报告给人类，不要跳过发布步骤假装完成，也不要改用本地路径依赖蒙混。
- 不许绕过 SDK 直接调用后端（`__TAURI_INTERNALS__.invoke`、`@tauri-apps/api` 直连），官方与第三方前端都一样。
- 旧仓库 `Ecmon-mc/mcugl-buildtool` 已于 2026-12-08 拆分删除，不要再往旧址推送或引用。

## 完成汇报格式

任务完成后，向人类汇报下表，逐项填实际核对结果（不要凭记忆填）：

| 位置 | 版本 | 方法数 | 状态 |
|---|---|---|---|
| 启动器内核（tauri） | apiVersion ___ | ___ 项 | HEAD ___ |
| SDK GitHub | ___ | ___ 项 | HEAD ___ |
| SDK npm | ___ | — | `npm view` 核对 ✓ |
| buildtool GitHub | ___ | kernel-methods.json ___ 项 | HEAD ___ |
| buildtool npm | ___ | — | `npm view` 核对 ✓ |

并附上本次增删/变更的方法名列表，以及各仓库的提交或 PR 链接。任何一项没完成，就明确写哪项没完成、卡在哪里，不要含糊带过。
