import { fileURLToPath, URL } from "node:url";

import tailwind from "@tailwindcss/vite";
import { TanStackRouterVite } from "@tanstack/router-plugin/vite";
import react from "@vitejs/plugin-react";
import { visualizer } from "rollup-plugin-visualizer";
import { defineConfig } from "vite";
import { VitePWA } from "vite-plugin-pwa";

import { resolveLocalBridgeUrlSync } from "../../packages/mxr-client/src/discovery.ts";
import { mxrVersion } from "./scripts/mxr-version";
import { keymapModules } from "./src/lib/actions/keymapPlugin";
import { pwaOptions } from "./src/lib/pwaConfig";

const BRIDGE_TARGET = resolveLocalBridgeUrlSync({
  instance: process.env.MXR_INSTANCE?.trim() || "mxr-dev",
});
const BRIDGE_WS_TARGET = BRIDGE_TARGET.replace(/^http/, "ws");

export default defineConfig({
  define: {
    MXR_BUILD_VERSION: JSON.stringify(mxrVersion()),
  },
  plugins: [
    keymapModules(),
    TanStackRouterVite({
      target: "react",
      routesDirectory: "./src/routes",
      generatedRouteTree: "./src/routeTree.gen.ts",
      autoCodeSplitting: true,
    }),
    react(),
    tailwind(),
    VitePWA(pwaOptions),
    process.env.ANALYZE === "1" &&
      visualizer({ filename: "dist/stats.html", template: "treemap", gzipSize: true }),
  ],
  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
      "@planetaryescape/mxr-client/generated": fileURLToPath(
        new URL("../../packages/mxr-client/src/generated.ts", import.meta.url),
      ),
      "@planetaryescape/mxr-client/node": fileURLToPath(
        new URL("../../packages/mxr-client/src/node.ts", import.meta.url),
      ),
      "@planetaryescape/mxr-client": fileURLToPath(
        new URL("../../packages/mxr-client/src/index.ts", import.meta.url),
      ),
    },
  },
  build: {
    target: "es2022",
    sourcemap: true,
    cssCodeSplit: true,
    rollupOptions: {
      output: {
        experimentalMinChunkSize: 25_000,

        manualChunks: (id) => {
          if (id.includes("virtual:mxr-action-catalog")) return "keymap-catalog";
          if (!id.includes("node_modules")) return undefined;
          if (id.includes("node_modules/react/") || id.includes("node_modules/react-dom/"))
            return "vendor-react";
          if (id.includes("node_modules/@tanstack")) return "vendor-tanstack";
          if (id.includes("node_modules/@radix-ui") || id.includes("node_modules/cmdk"))
            return "vendor-radix";
          if (id.includes("node_modules/lucide-react")) return "vendor-icons";
        },
      },
    },
  },
  server: {
    port: 5173,
    strictPort: true,
    proxy: {
      "/api": {
        target: BRIDGE_TARGET,
        changeOrigin: true,
        secure: false,
      },
      "/api/v1/events": {
        target: BRIDGE_WS_TARGET,
        ws: true,
        changeOrigin: true,
      },
    },
  },
});
