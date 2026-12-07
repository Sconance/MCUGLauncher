# AGENTS.md — MCUGLauncher 开发与 CI 协作规范

本文档供 AI 编程助手与协作者阅读。修改代码或提交 PR 前，请务必遵守以下架构边界与 CI 校验流程。

---

## 1. 前后端通信必须通过 `@mcugl/frontpack-sdk`

MCUGLauncher 的官方前端与第三方前端包（`.mcuglf`）共享同一套内核协议（`mcugl.kernel/v1`），**禁止前端绕过 SDK 直连后端业务命令**。

### 硬性边界
- **唯一调用入口**：所有业务内核命令必须放在 `src/api/commands/*.ts` 中，并通过 `src/api/invoke.ts` 导出的 `call()` 调用（底层统一经由 `@mcugl/frontpack-sdk` 的 `createKernel().call(...)` 转发，且 `command` 类型已收紧为 SDK 的 `KernelCommand`）。
- **禁止直接引入 `@tauri-apps/*`**：除 `src/api/window.ts` 与 `src/api/shellBridge.ts` 两个白名单文件外，其余 `src/` 文件一律禁止 `import` `@tauri-apps/*`。
- **宿主特权命令隔离**：前端包管理、内核自描述等宿主命令（`HOST_COMMANDS`）仅允许集中在 `src/api/commands/frontend.ts` 中通过 `callHost()` 调用。

### 新增或变更内核命令时的同步清单
只要在 `src-tauri` 新增、重命名或删除任何业务命令，**必须同步完成以下步骤**，否则前端/后端 CI 都会失败：

1. **后端注册**：在 `src-tauri/src/lib.rs` 的 `tauri::generate_handler![...]` 中注册命令。
2. **内核方法表登记**：在 `src-tauri/src/commands/kernel.rs` 的 `METHODS` 常量数组中添加命令名，并同步更新该文件单元测试中的 `METHODS.len()` 断言。
3. **同步 SDK 与构建工具**（位于仓库 [`mcugl-buildtool`](https://github.com/Ecmon-mc/mcugl-buildtool)）：
   - `sdk` 分支（`@mcugl/frontpack-sdk`）：更新 `src/commands.ts`、`src/methods.ts`，重新编译 `dist/`，升级版本号并发布 npm。
   - `buildtool` 分支（`@mcugl/frontpack-buildtool`）：同步更新 `shared/kernel-methods.json`、`shared/pack-frontend.mjs`、`templates/vite-react/frontend/src/actions.ts`、`tests/create.test.mjs`，运行 `npm test` 通过后升级版本号并发布 npm。
4. **更新本仓库依赖与演示后端**：
   - 升级 `MCUGLauncher/package.json` 中的 `@mcugl/frontpack-sdk` 依赖，确保 `npm run sdk:check` 通过。
   - 同步在 `src/demo/backend.ts` 补齐演示模式分支，避免 `npm run dev:demo` 报错。

---

## 2. CI 校验清单（修改完成后务必在本地先跑通）

### 前端 CI（在 `MCUGLauncher/` 目录执行）
```bash
npm ci               # CI 中执行；本地依赖已装可跳过
npm run build        # tsc 类型检查 + vite 生产构建
npm run dto:check    # 校验 schema 生成的 src/types/generated.ts 与定义一致
npm run sdk:check    # 校验 @mcugl/frontpack-sdk 的 KERNEL_METHODS 与 kernel.rs::METHODS 完全一致
npm run frontend:audit  # 审计 UI 解耦边界（@tauri-apps 白名单、call/callHost 边界、public/frontend.json）
```

### 后端 CI（在 `MCUGLauncher/src-tauri/` 目录执行）
```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

---

## 3. 常见 CI 踩坑提醒

- **`frontend:audit` 失败**：通常是在 `src/api/commands/*.ts` 中调用了未登记在 `src-tauri/src/commands/kernel.rs::METHODS` 的命令，或在非白名单文件直接引入了 `@tauri-apps/*`。
- **`sdk:check` 失败**：`kernel.rs::METHODS` 已变更，但未同步更新并升级 `@mcugl/frontpack-sdk`。
- **`dto:check` 失败**：修改了后端 schema/DTO 但未重新运行 `npm run dto:generate` 提交生成的 `src/types/generated.ts`。
- **`cargo clippy --all-targets -- -D warnings` 失败**：CI 将所有 Clippy 警告视为错误。避免编写过深嵌套的返回元组（如 `Result<(Option<Vec<u8>>, Option<Vec<u8>>), String>` 会触发 `clippy::type_complexity`），请优先拆分为具名结构体或类型别名。
- **`cargo test --all-targets` 失败**：`kernel.rs` 内置测试会强校验 `METHODS` 与 `lib.rs` 注册表一致以及 `METHODS.len()` 数量一致，增删命令后务必同步更新断言。
