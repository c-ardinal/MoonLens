#!/usr/bin/env node
// Release file names, one rule for every platform:
//   MoonLens_<version>_<platform>_<arch>[_<note>].<ext>
//   platform: windows | apple-mac | intel-mac | linux
//   arch:     x64 | arm64 (one name per architecture, whatever the
//             bundler calls it: amd64, x86_64, aarch64…)
//
// Usage: node scripts/release-assets.mjs <bundle dir> <platform> <arch> <out dir>
//   e.g. node scripts/release-assets.mjs src-tauri/target/release/bundle linux x64 dist
// Copies the packages the Tauri bundler wrote (.deb / .rpm / .AppImage /
// .dmg) to <out dir> under their release names and prints their paths.
// Anything else (the updater's .app.tar.gz, the .app folder) is left out.

import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');

export const PLATFORMS = ['windows', 'apple-mac', 'intel-mac', 'linux'];
export const ARCHES = ['x64', 'arm64'];

/** The packages each platform ships, by file extension. */
const PACKAGES = {
  linux: ['.AppImage', '.deb', '.rpm'],
  'apple-mac': ['.dmg'],
  'intel-mac': ['.dmg'],
  windows: ['.zip'],
};

/** `MoonLens_<version>_<platform>_<arch>[_<note>]<ext>` (`ext` with its dot). */
export function assetName({ version, platform, arch, note, ext }) {
  if (!PLATFORMS.includes(platform)) throw new Error(`unknown platform ${platform}`);
  if (!ARCHES.includes(arch)) throw new Error(`unknown arch ${arch}`);
  if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$/.test(version)) throw new Error(`bad version ${version}`);
  return ['MoonLens', version, platform, arch, ...(note ? [note] : [])].join('_') + ext;
}

/** Files under `dir`, recursively (the bundler writes one folder per format). */
function files(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    // A `.app` bundle is a folder: not a release file.
    if (statSync(path).isDirectory()) return name.endsWith('.app') ? [] : files(path);
    return [path];
  });
}

/**
 * Copy the packages of `platform` found in `bundleDir` to `outDir` under
 * their release names. Fails when a package is missing or found twice,
 * so a release never ships a stale or partial set.
 */
export function collect({ bundleDir, platform, arch, version, outDir }) {
  const found = files(bundleDir);
  mkdirSync(outDir, { recursive: true });
  return PACKAGES[platform].map((ext) => {
    const matches = found.filter((f) => f.endsWith(ext));
    if (matches.length !== 1) {
      throw new Error(`expected one ${ext} in ${bundleDir}, found ${matches.length}`);
    }
    const out = join(outDir, assetName({ version, platform, arch, ext }));
    copyFileSync(matches[0], out);
    return out;
  });
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [bundleDir, platform, arch, outDir] = process.argv.slice(2);
  if (!bundleDir || !platform || !arch || !outDir || !existsSync(bundleDir)) {
    console.error('usage: node scripts/release-assets.mjs <bundle dir> <platform> <arch> <out dir>');
    process.exit(2);
  }
  const { version } = JSON.parse(readFileSync(join(root, 'src-tauri/tauri.conf.json'), 'utf8'));
  for (const path of collect({ bundleDir, platform, arch, version, outDir })) console.log(path);
}
