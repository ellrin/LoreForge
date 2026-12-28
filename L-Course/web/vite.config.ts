import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import { createReadStream, existsSync, statSync } from "node:fs";
import pathMod from "node:path";
import { fileURLToPath } from "node:url";

const path = (value: string) => fileURLToPath(new URL(value, import.meta.url));
const artAssetsRoot = path("../docs/art/assets");

function serveArtAssets(): Plugin {
  const mime = (file: string) =>
    file.endsWith(".png")
      ? "image/png"
      : file.endsWith(".webp")
        ? "image/webp"
        : file.endsWith(".svg")
          ? "image/svg+xml"
          : "application/octet-stream";

  const handler = (req: import("node:http").IncomingMessage, res: import("node:http").ServerResponse, next: () => void) => {
    const rawUrl = (req.url || "").split("?")[0];
    if (!rawUrl.startsWith("/art-assets/")) return next();
    const rel = decodeURIComponent(rawUrl.slice("/art-assets/".length));
    const resolved = pathMod.resolve(artAssetsRoot, rel);
    if (!resolved.startsWith(artAssetsRoot) || !existsSync(resolved) || !statSync(resolved).isFile()) {
      res.statusCode = 404;
      res.end("Not found");
      return;
    }
    res.setHeader("Content-Type", mime(resolved));
    res.setHeader("Cache-Control", "no-cache");
    createReadStream(resolved).pipe(res);
  };

  return {
    name: "serve-lcourse-art-assets",
    configureServer(server) {
      server.middlewares.use(handler);
    },
    configurePreviewServer(server) {
      server.middlewares.use(handler);
    },
  };
}

export default defineConfig({
  base: "./",
  resolve: { preserveSymlinks: true, dedupe: ["react", "react-dom", "three"] },
  plugins: [react(), serveArtAssets()],
  optimizeDeps: {
    include: ["three", "three/addons/utils/BufferGeometryUtils.js"],
  },
  build: {
    rollupOptions: {
      input: {
        main: path("./index.html"),
        modular: path("./modular.html"),
      },
      output: {
        manualChunks(id) {
          if (id.includes("node_modules/three")) return "vendor-three";
          if (id.includes("node_modules/katex")) return "vendor-katex";
          if (
            id.includes("node_modules/react/") ||
            id.includes("node_modules/react-dom/") ||
            id.includes("node_modules/scheduler/")
          ) {
            return "vendor-react";
          }
          return undefined;
        },
      },
    },
  },
  server: {
    port: 5180,
    proxy: {
      "/api": {
        target: "http://127.0.0.1:7910",
      },
      // the shared shell, served by the app
      ...Object.fromEntries(["/icons.js", "/shell.js", "/research.js", "/focus.js", "/base.css"].map((p) => [p, { target: "http://127.0.0.1:7910" }])),
    },
    strictPort: true,
    fs: { allow: [path("./"), path("../contracts"), path("../packs"), path("../docs/art/assets"), path("../../commons/ui/theme.css")] },
  },
});
