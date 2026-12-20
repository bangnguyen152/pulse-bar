import { resolve } from "node:path";
import { defineConfig } from "vite";

export default defineConfig({
  clearScreen: false,
  server: {
    port: 1422,
    strictPort: true,
  },
  build: {
    outDir: "dist-web",
    emptyOutDir: true,
    target: "es2022",
    rollupOptions: {
      input: {
        bar: resolve(__dirname, "index.html"),
        flyout: resolve(__dirname, "flyout.html"),
      },
    },
  },
});
