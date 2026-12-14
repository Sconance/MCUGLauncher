import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
// @ts-expect-error type error without @types/node package
import process from "node:process";

const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(({ mode }) => {
  const demo = mode === "demo";

  return {
    plugins: [react()],
    build: { outDir: demo ? "dist-demo" : "dist" },

    // `@mcugl/frontpack-sdk` 为零依赖纯 ESM，排除预构建避免本地同步 dist 后命中旧缓存导致白屏。
    optimizeDeps: {
      exclude: ["@mcugl/frontpack-sdk"],
    },

    // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
    //
    // 1. prevent Vite from obscuring rust errors
    clearScreen: false,
    // 2. tauri expects a fixed port, fail if that port is not available
    server: {
      // 演示模式单独用 5174，避免和 tauri dev 的 1420 抢端口
      port: demo ? 5174 : 1420,
      strictPort: true,
      host: host || false,
      hmr: host
        ? {
            protocol: "ws",
            host,
            port: 1421,
          }
        : undefined,
      watch: {
        // 3. tell Vite to ignore watching `src-tauri`
        ignored: ["**/src-tauri/**"],
      },
    },
  };
});
