import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

/** Like the app's own policy, so that tests notice what it would block. */
const policy =
  "default-src 'self'; img-src 'self' https: http: data:; style-src 'self'; script-src 'self'";

export default defineConfig(({ mode }) => ({
  plugins: [react()],
  build: { outDir: mode === "mock" ? "dist-mock" : "dist", target: "chrome120" },
  server: { port: 5173, strictPort: true },
  preview: { port: 4173, strictPort: true, headers: { "Content-Security-Policy": policy } },
}));
