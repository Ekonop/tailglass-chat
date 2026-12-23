import { defineConfig } from "vite";
import { resolve } from "node:path";

// Two entry points: the chat client (index.html) and the phone-verification
// demo (verify-demo.html). Both bundle from src/. Vercel serves `dist/`.
export default defineConfig({
  root: ".",
  build: {
    outDir: "dist",
    emptyOutDir: true,
    target: "es2022",
    rollupOptions: {
      input: {
        main: resolve(__dirname, "index.html"),
        verify: resolve(__dirname, "verify-demo.html"),
      },
    },
  },
  server: { port: 5173 },
  optimizeDeps: { exclude: ["./pkg/tailglass_web.js"] },
});
