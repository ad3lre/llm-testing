import { defineConfig } from "vite";
import basicSsl from "@vitejs/plugin-basic-ssl";
import solid from "vite-plugin-solid";

const apiTarget = process.env.LUMA_API_PROXY ?? "http://127.0.0.1:8080";

export default defineConfig({
  plugins: [solid(), basicSsl()],
  server: {
    port: 5173,
    host: "0.0.0.0",
    strictPort: true,
    proxy: {
      // Forward API + WS calls to the Rust backend during development.
      "/api": { target: apiTarget, changeOrigin: true },
      "/sim": { target: apiTarget, ws: true, changeOrigin: true },
      "/admin": { target: apiTarget, changeOrigin: true },
      "/health": { target: apiTarget, changeOrigin: true },
      "/ready": { target: apiTarget, changeOrigin: true },
    },
  },
});
