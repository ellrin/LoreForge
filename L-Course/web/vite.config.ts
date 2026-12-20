import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { fileURLToPath } from "node:url";

const path = (value: string) => fileURLToPath(new URL(value, import.meta.url));

export default defineConfig({
  base: "./",
  resolve: { preserveSymlinks: true, dedupe: ["react", "react-dom", "three"] },
  plugins: [react()],
  optimizeDeps: {
    include: ["three", "three/addons/utils/BufferGeometryUtils.js"],
  },
  server: {
    port: 5180,
    proxy: {
      "^/api/(?:health|world|districts/[a-zA-Z0-9_-]+|packs/[a-zA-Z0-9_-]+/(?:pack|cards|stages/[a-zA-Z0-9_-]+)\\.json)$":
        {
          target: "http://127.0.0.1:7910",
          bypass(req) {
            if (req.method !== "GET") {
              return false;
            }
          },
        },
    },
    strictPort: true,
    fs: { allow: [path("./"), path("../../commons/ui/theme.css")] },
  },
});
