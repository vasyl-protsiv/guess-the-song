import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// https://vite.dev/config/
export default defineConfig({
  plugins: [
    react({
      babel: {
        plugins: ["babel-plugin-react-compiler"],
      },
    }),
  ],
  server: {
    proxy: {
      "/ws": {
        target: "http://localhost:3000",
        changeOrigin: true,
        ws: true,
      },
      "/album_cover": {
        target: "http://localhost:3000",
        changeOrigin: true,
      },
    },
  },
});
