import { readFileSync, writeFileSync } from "node:fs";

const version = readFileSync(new URL("../VERSION", import.meta.url), "utf8").trim();
const semverPattern =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/;

if (!semverPattern.test(version)) {
  throw new Error(`VERSION must contain one semantic version, got: ${JSON.stringify(version)}`);
}

const packageJson = JSON.parse(readFileSync(new URL("../package.json", import.meta.url), "utf8"));
const packageLock = JSON.parse(
  readFileSync(new URL("../package-lock.json", import.meta.url), "utf8"),
);
const tauriConfig = JSON.parse(
  readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"),
);

if (packageLock.packages?.[""] === undefined) {
  throw new Error("package-lock.json is missing the root package entry.");
}

const packageName = packageJson.name;
const cargoManifestPath = new URL("../src-tauri/Cargo.toml", import.meta.url);
const coreManifestPath = new URL("../crates/wilma-core/Cargo.toml", import.meta.url);
const cargoLockPath = new URL("../Cargo.lock", import.meta.url);
let cargoManifest = readFileSync(cargoManifestPath, "utf8");
let coreManifest = readFileSync(coreManifestPath, "utf8");
let cargoLock = readFileSync(cargoLockPath, "utf8");

function synchronizeCargoPackage(manifest, lock, expectedName) {
  const packageSectionStart = manifest.indexOf("[package]");

  if (packageSectionStart === -1) {
    throw new Error(`${expectedName}/Cargo.toml is missing its [package] section.`);
  }

  const packageBodyStart = packageSectionStart + "[package]".length;
  const nextSection = /^\[/m.exec(manifest.slice(packageBodyStart));
  const packageSectionEnd =
    nextSection === null ? manifest.length : packageBodyStart + nextSection.index;
  const packageSection = manifest.slice(packageBodyStart, packageSectionEnd);
  const cargoName = /^name\s*=\s*"([^"]+)"/m.exec(packageSection)?.[1];

  if (cargoName !== expectedName) {
    throw new Error(`${expectedName}/Cargo.toml declares package name ${JSON.stringify(cargoName)}.`);
  }

  const cargoManifestVersion = /^version\s*=\s*"[^"]+"/m;
  if (!cargoManifestVersion.test(packageSection)) {
    throw new Error(`${expectedName}/Cargo.toml [package] section is missing its version.`);
  }
  manifest = `${manifest.slice(0, packageBodyStart)}${packageSection.replace(
    cargoManifestVersion,
    `version = "${version}"`,
  )}${manifest.slice(packageSectionEnd)}`;

  const escapedCargoName = cargoName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const cargoLockVersion = new RegExp(
    `(\\[\\[package\\]\\]\\r?\\nname = "${escapedCargoName}"\\r?\\nversion = ")[^"]+(")`,
  );
  if (!cargoLockVersion.test(lock)) {
    throw new Error(`Cargo.lock is missing the ${cargoName} package entry.`);
  }
  lock = lock.replace(cargoLockVersion, `$1${version}$2`);

  return { manifest, lock };
}

({ manifest: cargoManifest, lock: cargoLock } = synchronizeCargoPackage(
  cargoManifest,
  cargoLock,
  packageName,
));
({ manifest: coreManifest, lock: cargoLock } = synchronizeCargoPackage(
  coreManifest,
  cargoLock,
  "wilma-core",
));

packageJson.version = version;
packageLock.version = version;
packageLock.packages[""].version = version;
tauriConfig.version = version;

const files = [
  ["package.json", `${JSON.stringify(packageJson, null, 2)}\n`],
  ["package-lock.json", `${JSON.stringify(packageLock, null, 2)}\n`],
  ["src-tauri/Cargo.toml", cargoManifest],
  ["crates/wilma-core/Cargo.toml", coreManifest],
  ["Cargo.lock", cargoLock],
  ["src-tauri/tauri.conf.json", `${JSON.stringify(tauriConfig, null, 2)}\n`],
];
const checkOnly = process.argv.includes("--check");
const changed = [];

for (const [relativePath, contents] of files) {
  const fileUrl = new URL(`../${relativePath}`, import.meta.url);
  const existing = readFileSync(fileUrl, "utf8");
  if (existing === contents) continue;
  changed.push(relativePath);
  if (!checkOnly) writeFileSync(fileUrl, contents, "utf8");
}

if (checkOnly && changed.length > 0) {
  throw new Error(`Version drift from VERSION: ${changed.join(", ")}. Run npm run version:sync.`);
}

console.log(
  changed.length === 0
    ? `All package metadata matches VERSION ${version}.`
    : `Synchronized VERSION ${version} to ${changed.join(", ")}.`,
);
