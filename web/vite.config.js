import { defineConfig } from "vite";

// The wasm-bindgen output is copied from pkg/; treat it as static assets.
export default defineConfig({
  root: ".",
  build: {
    outDir: "dist",
    emptyOutDir: true,
    target: "es2022",
  },
  // Vercel serves `dist/` as a static site.
  server: { port: 5173 },
  optimizeDeps: { exclude: ["./pkg/tailglass_web.js"] },
});
