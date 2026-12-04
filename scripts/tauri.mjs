import { createRequire } from "node:module";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const args = process.argv.slice(2);
const command = args[0];

if (["build", "bundle", "dev"].includes(command)) {
  const syncResult = spawnSync(
    process.execPath,
    [fileURLToPath(new URL("./sync-version.mjs", import.meta.url))],
    { stdio: "inherit" },
  );
  if (syncResult.error !== undefined) throw syncResult.error;
  if (syncResult.status !== 0) process.exit(syncResult.status ?? 1);
}

const cliPath = require.resolve("@tauri-apps/cli/tauri.js");
const result = spawnSync(process.execPath, [cliPath, ...args], {
  stdio: "inherit",
});

if (result.error !== undefined) throw result.error;
process.exitCode = result.status ?? 1;
