// node --test scripts/release-assets.test.mjs
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { assetName, collect } from './release-assets.mjs';

test('one naming rule for every platform', () => {
  assert.equal(
    assetName({
      version: '0.1.0',
      platform: 'windows',
      arch: 'x64',
      ext: '.zip',
    }),
    'MoonLens_0.1.0_windows_x64.zip',
  );
  assert.equal(
    assetName({
      version: '0.1.0',
      platform: 'apple-mac',
      arch: 'arm64',
      ext: '.dmg',
    }),
    'MoonLens_0.1.0_apple-mac_arm64.dmg',
  );
  assert.equal(
    assetName({
      version: '0.2.0-rc.1',
      platform: 'linux',
      arch: 'x64',
      note: 'debug',
      ext: '.deb',
    }),
    'MoonLens_0.2.0-rc.1_linux_x64_debug.deb',
  );
  assert.throws(() => assetName({ version: '0.1.0', platform: 'mac', arch: 'x64', ext: '.dmg' }));
  assert.throws(() =>
    assetName({
      version: '0.1.0',
      platform: 'linux',
      arch: 'amd64',
      ext: '.deb',
    }),
  );
});

function bundle(files) {
  const dir = mkdtempSync(join(tmpdir(), 'bundle-'));
  for (const f of files) {
    mkdirSync(join(dir, f, '..'), { recursive: true });
    writeFileSync(join(dir, f), f);
  }
  return dir;
}

test('linux packages are renamed, the rest left out', () => {
  const dir = bundle(['deb/MoonLens_0.1.0_amd64.deb', 'rpm/MoonLens-0.1.0-1.x86_64.rpm', 'appimage/MoonLens_0.1.0_amd64.AppImage']);
  const out = join(dir, 'dist');
  collect({
    bundleDir: dir,
    platform: 'linux',
    arch: 'x64',
    version: '0.1.0',
    outDir: out,
  });
  assert.deepEqual(readdirSync(out).sort(), [
    'MoonLens_0.1.0_linux_x64.AppImage',
    'MoonLens_0.1.0_linux_x64.deb',
    'MoonLens_0.1.0_linux_x64.rpm',
  ]);
});

test('mac keeps the dmg only (no updater tarball, no .app folder)', () => {
  const dir = bundle(['dmg/MoonLens_0.1.0_aarch64.dmg', 'macos/MoonLens_aarch64.app.tar.gz', 'macos/MoonLens.app/Contents/Info.plist']);
  const out = join(dir, 'dist');
  collect({
    bundleDir: dir,
    platform: 'apple-mac',
    arch: 'arm64',
    version: '0.1.0',
    outDir: out,
  });
  assert.deepEqual(readdirSync(out), ['MoonLens_0.1.0_apple-mac_arm64.dmg']);
});

test('a missing or duplicate package fails', () => {
  assert.throws(
    () =>
      collect({
        bundleDir: bundle(['deb/a.deb']),
        platform: 'linux',
        arch: 'x64',
        version: '0.1.0',
        outDir: tmpdir(),
      }),
    /AppImage/,
  );
  assert.throws(
    () =>
      collect({
        bundleDir: bundle(['a/x.dmg', 'b/y.dmg']),
        platform: 'intel-mac',
        arch: 'x64',
        version: '0.1.0',
        outDir: tmpdir(),
      }),
    /found 2/,
  );
});
