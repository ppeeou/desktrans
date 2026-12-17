import process from "node:process";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// 모바일 기기에서 개발 서버에 접속할 때 Tauri가 넣어주는 값. 데스크톱에서는 비어 있다.
const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [react()],

  // Rust 컴파일 오류가 화면에서 지워지지 않게 한다.
  clearScreen: false,
  server: {
    // Tauri가 이 포트를 기대하므로, 사용 중이면 다른 포트로 넘어가지 않고 실패한다.
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**", "**/target/**"] },
  },

  test: {
    environment: "jsdom",
    setupFiles: ["./src/test-setup.ts"],
  },
});
