// Modified for Dok from Terax by Crynta. See NOTICE.
import { fileURLToPath } from "node:url";
import path from "node:path";
import { defineConfig } from "vite";
const root = fileURLToPath(new URL(".", import.meta.url));
export default defineConfig({
  root,
  resolve: { alias: { "@": path.resolve(root, "../../src") } },
  define: {
    __DOK_IPC_BASE_URL__: JSON.stringify(process.env.DOK_IPC_BASE_URL),
    __DOK_IPC_TREE__: JSON.stringify(process.env.DOK_IPC_TREE),
  },
  build: {
    target: "es2022",
    outDir: process.env.DOK_IPC_DIST,
    emptyOutDir: true,
  },
});
