#!/usr/bin/env node
/**
 * 后端内核用法与 @mcugl/frontpack-sdk 对齐校验脚本：
 * 1. `src-tauri/src/commands/kernel.rs::METHODS` 与 SDK `KERNEL_METHODS` 数量、名称、顺序完全一致；
 * 2. `src-tauri/src/lib.rs::generate_handler![...]` 注册了 SDK 声明的全部 `KERNEL_METHODS` 与 `HOST_COMMANDS`；
 * 3. `src-tauri/src/commands/*.rs` 中每个 `#[tauri::command]` 的参数名与 SDK `CommandArgsMap` 契约兼容：
 *    - Rust 侧必填参数（非 `Option<...>`）必须在 SDK 中声明为必填；
 *    - SDK 声明的全部参数（必填或可选）必须在 Rust 侧被接收；
 *    - Rust 侧多出的可选参数（`Option<...>`）向后兼容，仅输出提示不阻塞 CI。
 *
 * 用法：
 *   node scripts/check-backend-sdk.mjs [--sdk <sdk-repo-or-pkg-dir>]
 *
 * 未传 `--sdk` 时默认读取 `node_modules/@mcugl/frontpack-sdk`。
 */

import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";

function parseArgs(argv) {
  let sdkDir = null;
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === "--sdk") {
      sdkDir = argv[++i];
      if (!sdkDir) {
        console.error("[backend:sdk:check] --sdk 需要指定目录路径。");
        process.exit(1);
      }
    }
  }
  return { sdkDir: sdkDir ? resolve(sdkDir) : resolve("node_modules/@mcugl/frontpack-sdk") };
}

function resolveSdkCommandsFile(sdkDir) {
  const candidates = [
    join(sdkDir, "src", "commands.ts"),
    join(sdkDir, "dist", "commands.d.ts"),
  ];
  for (const file of candidates) {
    if (existsSync(file)) return file;
  }
  console.error(
    `[backend:sdk:check] 在 ${sdkDir} 下未找到 src/commands.ts 或 dist/commands.d.ts。`,
  );
  process.exit(1);
}

function quotedStrings(block) {
  return [...block.matchAll(/"([^"\\]+)"/g)].map((match) => match[1]);
}

function parseSdkCommands(sdkSource, sdkDir) {
  let kernelMethods = null;
  let hostCommands = null;

  const kmTs = sdkSource.match(/export\s+const\s+KERNEL_METHODS\s*=\s*\[([\s\S]*?)\]\s*as\s+const/);
  const kmDts = sdkSource.match(/export\s+declare\s+const\s+KERNEL_METHODS\s*:\s*readonly\s*\[([\s\S]*?)\]/);
  if (kmTs) kernelMethods = quotedStrings(kmTs[1]);
  else if (kmDts) kernelMethods = quotedStrings(kmDts[1]);

  const hcTs = sdkSource.match(/export\s+const\s+HOST_COMMANDS\s*=\s*\[([\s\S]*?)\]\s*as\s+const/);
  const hcDts = sdkSource.match(/export\s+declare\s+const\s+HOST_COMMANDS\s*:\s*readonly\s*\[([\s\S]*?)\]/);
  if (hcTs) hostCommands = quotedStrings(hcTs[1]);
  else if (hcDts) hostCommands = quotedStrings(hcDts[1]);

  if (!kernelMethods || !hostCommands) {
    const jsPath = join(sdkDir, "dist", "commands.js");
    if (existsSync(jsPath)) {
      const jsSource = readFileSync(jsPath, "utf8");
      if (!kernelMethods) {
        const m = jsSource.match(/export\s+const\s+KERNEL_METHODS\s*=\s*\[([\s\S]*?)\]/);
        if (m) kernelMethods = quotedStrings(m[1]);
      }
      if (!hostCommands) {
        const m = jsSource.match(/export\s+const\s+HOST_COMMANDS\s*=\s*\[([\s\S]*?)\]/);
        if (m) hostCommands = quotedStrings(m[1]);
      }
    }
  }

  if (!kernelMethods || !hostCommands) {
    console.error("[backend:sdk:check] 无法从 SDK 解析 KERNEL_METHODS 或 HOST_COMMANDS。");
    process.exit(1);
  }

  const mapMatch = sdkSource.match(/export\s+interface\s+CommandArgsMap\s*\{([\s\S]*?)\n\}/);
  if (!mapMatch) {
    console.error("[backend:sdk:check] 无法从 SDK 解析 CommandArgsMap。");
    process.exit(1);
  }

  const argsMap = new Map();
  const body = mapMatch[1];
  let i = 0;
  while (i < body.length) {
    const m = body.slice(i).match(/^\s*([a-z0-9_]+)\s*:\s*/);
    if (!m) {
      i += 1;
      continue;
    }
    const name = m[1];
    i += m[0].length;
    if (body.slice(i).startsWith("undefined")) {
      argsMap.set(name, { required: [], optional: [] });
      i += "undefined".length;
      if (body[i] === ";") i += 1;
    } else if (body[i] === "{") {
      let depth = 0;
      const start = i;
      while (i < body.length) {
        if (body[i] === "{") depth += 1;
        else if (body[i] === "}") {
          depth -= 1;
          if (depth === 0) {
            i += 1;
            break;
          }
        }
        i += 1;
      }
      const objStr = body.slice(start + 1, i - 1);
      const required = [];
      const optional = [];
      for (const prop of objStr.matchAll(/([a-zA-Z0-9_]+)(\?)?\s*:/g)) {
        if (prop[2]) optional.push(prop[1]);
        else required.push(prop[1]);
      }
      argsMap.set(name, { required, optional });
      if (body[i] === ";") i += 1;
    } else {
      i += 1;
    }
  }

  return { kernelMethods, hostCommands, argsMap };
}

function readRustKernelMethods() {
  const kernelPath = "src-tauri/src/commands/kernel.rs";
  const source = readFileSync(kernelPath, "utf8");
  const methodsStart = source.indexOf("pub const METHODS");
  const arrayStart = source.indexOf("&[", methodsStart);
  const arrayEnd = source.indexOf("];", arrayStart);
  if (methodsStart < 0 || arrayStart < 0 || arrayEnd < 0) {
    console.error(`[backend:sdk:check] 无法解析 ${kernelPath} 里的 METHODS 表。`);
    process.exit(1);
  }
  return quotedStrings(source.slice(arrayStart, arrayEnd));
}

function readRegisteredCommands() {
  const libPath = "src-tauri/src/lib.rs";
  const source = readFileSync(libPath, "utf8");
  const start = source.indexOf("generate_handler![");
  const end = source.indexOf("])", start);
  if (start < 0 || end < 0) {
    console.error(`[backend:sdk:check] 无法解析 ${libPath} 里的 generate_handler!。`);
    process.exit(1);
  }
  const block = source.slice(start, end);
  return new Set([...block.matchAll(/commands::(?:\w+::)*(\w+)/g)].map((m) => m[1]));
}

function snakeToCamel(name) {
  return name.replace(/_([a-z0-9])/g, (_, ch) => ch.toUpperCase());
}

function readRustCommandSignatures() {
  const cmdDir = "src-tauri/src/commands";
  const signatures = new Map();
  const fnRe =
    /#\[tauri::command(?:\(([^)]*)\))?\]\s*(?:#\[[^\]]*\]\s*)*pub\s+(?:async\s+)?fn\s+([a-z0-9_]+)\s*\(([\s\S]*?)\)\s*(?:->|\{)/g;

  for (const entry of readdirSync(cmdDir)) {
    if (!entry.endsWith(".rs")) continue;
    const source = readFileSync(join(cmdDir, entry), "utf8");
    let match;
    while ((match = fnRe.exec(source)) !== null) {
      const attr = match[1] ?? "";
      const fnName = match[2];
      const paramsStr = match[3];
      const keepSnake = attr.includes("snake_case");

      const rawParams = [];
      let depth = 0;
      let current = "";
      for (const ch of paramsStr) {
        if (ch === "<" || ch === "(" || ch === "[" || ch === "{") depth += 1;
        else if (ch === ">" || ch === ")" || ch === "]" || ch === "}") depth -= 1;
        if (ch === "," && depth === 0) {
          rawParams.push(current.trim());
          current = "";
        } else {
          current += ch;
        }
      }
      if (current.trim()) rawParams.push(current.trim());

      const required = [];
      const optional = [];
      for (const rawParam of rawParams) {
        const cleaned = rawParam.replace(/#\[[^\]]*\]\s*/g, "").trim();
        const pm = cleaned.match(/^(?:mut\s+)?([a-z0-9_]+)\s*:\s*([\s\S]+)$/);
        if (!pm) continue;
        const paramName = pm[1];
        const paramType = pm[2].trim();
        if (/^(?:tauri::)?(?:State|AppHandle|Window|WebviewWindow)\b/.test(paramType)) {
          continue;
        }
        const wireName = keepSnake ? paramName : snakeToCamel(paramName);
        if (/^Option\s*</.test(paramType)) optional.push(wireName);
        else required.push(wireName);
      }

      signatures.set(fnName, { required, optional, file: entry });
    }
  }
  return signatures;
}

const { sdkDir } = parseArgs(process.argv.slice(2));
const sdkCommandsFile = resolveSdkCommandsFile(sdkDir);
const sdkSource = readFileSync(sdkCommandsFile, "utf8");
const { kernelMethods: sdkMethods, hostCommands: sdkHostCommands, argsMap } = parseSdkCommands(
  sdkSource,
  sdkDir,
);

const rustMethods = readRustKernelMethods();
const registered = readRegisteredCommands();
const rustSignatures = readRustCommandSignatures();

const errors = [];
const notices = [];

// 1. 校验 kernel.rs::METHODS 与 SDK KERNEL_METHODS 完全一致
const sdkMethodSet = new Set(sdkMethods);
const rustMethodSet = new Set(rustMethods);
for (const method of sdkMethods) {
  if (!rustMethodSet.has(method)) {
    errors.push(`后端 kernel.rs::METHODS 缺少 SDK 声明的内核方法："${method}"`);
  }
}
for (const method of rustMethods) {
  if (!sdkMethodSet.has(method)) {
    errors.push(`后端 kernel.rs::METHODS 多出 SDK 未声明的内核方法："${method}"`);
  }
}
if (
  rustMethods.length === sdkMethods.length &&
  rustMethods.some((method, index) => method !== sdkMethods[index])
) {
  const index = rustMethods.findIndex((method, i) => method !== sdkMethods[i]);
  errors.push(
    `METHODS 顺序与 SDK 不一致（第 ${index + 1} 项：后端 "${rustMethods[index]}"，SDK "${sdkMethods[index]}"）`,
  );
}

// 2. 校验 lib.rs 注册表覆盖 SDK 的全部 KERNEL_METHODS 与 HOST_COMMANDS
for (const method of sdkMethods) {
  if (!registered.has(method)) {
    errors.push(`src-tauri/src/lib.rs 未注册 SDK 内核命令："${method}"`);
  }
}
for (const command of sdkHostCommands) {
  if (!registered.has(command)) {
    errors.push(`src-tauri/src/lib.rs 未注册 SDK 宿主命令："${command}"`);
  }
}

// 3. 校验每个 #[tauri::command] 的参数与 SDK CommandArgsMap 对齐
for (const [command, sdkArgs] of argsMap.entries()) {
  const rustSig = rustSignatures.get(command);
  if (!rustSig) {
    errors.push(`src-tauri/src/commands/ 中未找到 #[tauri::command] "${command}"`);
    continue;
  }

  const rustAll = new Set([...rustSig.required, ...rustSig.optional]);
  const sdkAll = new Set([...sdkArgs.required, ...sdkArgs.optional]);

  for (const reqParam of rustSig.required) {
    if (!sdkArgs.required.includes(reqParam)) {
      errors.push(
        `命令 "${command}"（${rustSig.file}）的必填参数 "${reqParam}" 在 SDK CommandArgsMap 中未声明为必填`,
      );
    }
  }
  for (const sdkParam of sdkAll) {
    if (!rustAll.has(sdkParam)) {
      errors.push(
        `命令 "${command}"（${rustSig.file}）未接收 SDK CommandArgsMap 声明的参数 "${sdkParam}"`,
      );
    }
  }
  const extraOptional = rustSig.optional.filter((param) => !sdkAll.has(param));
  if (extraOptional.length > 0) {
    notices.push(
      `命令 "${command}"（${rustSig.file}）包含 SDK 尚未声明的可选参数：${extraOptional.join(", ")}`,
    );
  }
}

if (notices.length > 0) {
  console.log("[backend:sdk:check] 向后兼容提示（不阻塞 CI）：");
  for (const notice of notices) console.log(`  - ${notice}`);
}

if (errors.length > 0) {
  console.error("[backend:sdk:check] 后端内核用法与 @mcugl/frontpack-sdk 不一致：");
  for (const error of errors) console.error(`  - ${error}`);
  process.exit(1);
}

console.log(
  `[backend:sdk:check] 通过：内核方法 ${sdkMethods.length} 项、宿主命令 ${sdkHostCommands.length} 项、命令参数契约 ${argsMap.size} 项均与 SDK 对齐。`,
);
