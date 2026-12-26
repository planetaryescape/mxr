import { fileURLToPath, URL } from "node:url";

import tailwind from "@tailwindcss/vite";
import { TanStackRouterVite } from "@tanstack/router-plugin/vite";
import react from "@vitejs/plugin-react";
import { visualizer } from "rollup-plugin-visualizer";
import { defineConfig } from "vite";
import { VitePWA } from "vite-plugin-pwa";

import { resolveLocalBridgeUrlSync } from "../../sdks/typescript/src/discovery.ts";
import { mxrVersion } from "./scripts/mxr-version";
import { compressPlugin } from "./src/lib/compressPlugin";
import { keymapModules } from "./src/lib/actions/keymapPlugin";
import { pwaOptions } from "./src/lib/pwaConfig";
import { routeCodePlugin } from "./src/lib/routeCodePlugin";

const RADIX_FOR_DIALOGS =
  /node_modules\/(?:cmdk|@radix-ui\/react-(?:select|scroll-area|switch|alert-dialog|collapsible))\//;

const RADIX =
  /node_modules\/(?:@radix-ui|@floating-ui|aria-hidden|react-remove-scroll|react-remove-scroll-bar|react-style-singleton|use-callback-ref|use-sidecar)\//;

function bridgeProxy() {
  const target = resolveLocalBridgeUrlSync({
    instance: process.env.MXR_INSTANCE?.trim() || "mxr-dev",
  });
  return {
    "/api": { target, changeOrigin: true, secure: false },
    "/api/v1/events": { target: target.replace(/^http/, "ws"), ws: true, changeOrigin: true },
  };
}

export default defineConfig(({ command }) => ({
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
    routeCodePlugin(),
    compressPlugin(),
    VitePWA(pwaOptions),
    process.env.ANALYZE === "1" &&
      visualizer({ filename: "dist/stats.html", template: "treemap", gzipSize: true }),
  ],
  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
      "mxr-sdk/generated": fileURLToPath(
        new URL("../../sdks/typescript/src/generated.ts", import.meta.url),
      ),
      "mxr-sdk/node": fileURLToPath(
        new URL("../../sdks/typescript/src/node.ts", import.meta.url),
      ),
      "mxr-sdk": fileURLToPath(
        new URL("../../sdks/typescript/src/index.ts", import.meta.url),
      ),
    },
  },
  build: {
    target: "es2022",
    sourcemap: true,
    cssCodeSplit: true,
    rollupOptions: {
      output: {
        experimentalMinChunkSize: 10_000,

        manualChunks: (id) => {
          if (id.includes("virtual:mxr-action-catalog")) return "keymap-catalog";
          if (!id.includes("node_modules")) return undefined;
          if (id.includes("node_modules/react/") || id.includes("node_modules/react-dom/"))
            return "vendor-react";
          if (id.includes("node_modules/@tanstack")) return "vendor-tanstack";
          if (RADIX_FOR_DIALOGS.test(id)) return "vendor-dialogs";
          if (RADIX.test(id)) return "vendor-radix";
          if (id.includes("node_modules/lucide-react")) return "vendor-icons";
        },
      },
    },
  },
  server: {
    port: 5173,
    strictPort: true,
    proxy: command === "serve" ? bridgeProxy() : undefined,
  },
}));
