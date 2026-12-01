// node --test scripts/tauri.test.mjs
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { test } from 'node:test';
import {
  cmakeGenerator,
  fallbackTargetDir,
  findOnPath,
  mergeEnv,
  parseSetOutput,
  prepareWindowsEnv,
  staleCMakeBuildDirs,
} from './tauri.mjs';

test('set output parses into an env map, skipping cmd-internal =C: entries', () => {
  const env = parseSetOutput('=C:=C:\\\r\nPath=C:\\a;C:\\b\r\nVCINSTALLDIR=C:\\VS\\VC\\\r\nX=a=b\r\n');
  assert.deepEqual(env, { Path: 'C:\\a;C:\\b', VCINSTALLDIR: 'C:\\VS\\VC\\', X: 'a=b' });
});

test('mergeEnv overwrites case-insensitively without duplicate keys', () => {
  const env = mergeEnv({ Path: 'old', Keep: '1' }, { PATH: 'new', CMAKE_GENERATOR: 'Ninja' });
  assert.deepEqual(env, { Keep: '1', PATH: 'new', CMAKE_GENERATOR: 'Ninja' });
});

test('findOnPath honours PATHEXT and quoted dirs', () => {
  // Windows のファイル名は大文字・小文字を無区別。
  const files = new Set([join('C:/tools', 'ninja.exe').toLowerCase()]);
  const exists = (p) => files.has(p.toLowerCase());
  const env = { Path: 'C:/none;"C:/tools"', PATHEXT: '.COM;.EXE' };
  assert.equal(findOnPath('ninja', env, exists), join('C:/tools', 'ninja.EXE'));
  assert.equal(findOnPath('cmake', env, exists), null);
});

test('cmakeGenerator reads the cached generator', () => {
  assert.equal(cmakeGenerator('A:STRING=1\nCMAKE_GENERATOR:INTERNAL=Visual Studio 17 2022\r\n'), 'Visual Studio 17 2022');
  assert.equal(cmakeGenerator('A:STRING=1\n'), null);
});

test('staleCMakeBuildDirs finds out/build dirs of other generators, incl. per-triple dirs', () => {
  const target = mkdtempSync(join(tmpdir(), 'tauri-target-'));
  const cache = (rel, gen) => {
    const dir = join(target, rel, 'out', 'build');
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, 'CMakeCache.txt'), `CMAKE_GENERATOR:INTERNAL=${gen}\n`);
    return dir;
  };
  const vs = cache('debug/build/llama-cpp-sys-2-aaa', 'Visual Studio 17 2022');
  cache('debug/build/whisper-rs-sys-bbb', 'Ninja');
  const triple = cache('x86_64-pc-windows-msvc/release/build/llama-cpp-sys-2-ccc', 'Visual Studio 17 2022');
  mkdirSync(join(target, 'debug', 'build', 'serde-ddd', 'out'), { recursive: true });
  assert.deepEqual(staleCMakeBuildDirs(target, 'Ninja').sort(), [vs, triple].sort());
  assert.deepEqual(staleCMakeBuildDirs(join(target, 'missing'), 'Ninja'), []);
});

function deps(over = {}) {
  const calls = { removed: [], vcvars: 0 };
  return {
    calls,
    deps: {
      root: 'C:/repo',
      findVcvars: () => 'C:/VS/vcvars64.bat',
      loadVcvars: () => {
        calls.vcvars++;
        return { VCINSTALLDIR: 'C:/VS/VC/', PATH: 'C:/VS/bin' };
      },
      findNinja: (env) => (env.PATH ?? env.Path ?? '').includes('C:/VS/bin'),
      targetDir: () => 'C:/t',
      staleDirs: () => ['C:/t/debug/build/llama-cpp-sys-2-aaa/out/build'],
      remove: (dir) => calls.removed.push(dir),
      ...over,
    },
  };
}

test('explicit CMAKE_GENERATOR is left untouched', () => {
  const { deps: d, calls } = deps();
  const { env, notes } = prepareWindowsEnv({ CMAKE_GENERATOR: 'Visual Studio 17 2022' }, d);
  assert.equal(env.CMAKE_GENERATOR, 'Visual Studio 17 2022');
  assert.deepEqual(notes, []);
  assert.equal(calls.vcvars, 0);
  assert.deepEqual(calls.removed, []);
});

test('loads vcvars, selects Ninja and removes stale CMake build dirs', () => {
  const { deps: d, calls } = deps();
  const { env, notes } = prepareWindowsEnv({ Path: 'C:/Windows' }, d);
  assert.equal(env.CMAKE_GENERATOR, 'Ninja');
  assert.equal(env.VCINSTALLDIR, 'C:/VS/VC/');
  assert.equal(calls.vcvars, 1);
  assert.deepEqual(calls.removed, ['C:/t/debug/build/llama-cpp-sys-2-aaa/out/build']);
  assert.equal(notes.length, 1);
});

test('an already loaded MSVC shell skips vcvars', () => {
  const { deps: d, calls } = deps();
  const { env } = prepareWindowsEnv({ VCINSTALLDIR: 'C:/VS/VC/', PATH: 'C:/VS/bin' }, d);
  assert.equal(env.CMAKE_GENERATOR, 'Ninja');
  assert.equal(calls.vcvars, 0);
});

test('no Visual Studio or no Ninja falls back to MSBuild with a hint', () => {
  for (const over of [{ findVcvars: () => null }, { findNinja: () => false }]) {
    const { deps: d, calls } = deps(over);
    const { env, notes } = prepareWindowsEnv({ Path: 'C:/Windows' }, d);
    assert.equal(env.CMAKE_GENERATOR, undefined);
    assert.ok(notes.length > 0);
    assert.deepEqual(calls.removed, []);
  }
});

test('the target dir from Cargo is scanned with the prepared env', () => {
  let seenEnv;
  let scanned;
  const { deps: d } = deps({
    targetDir: (env) => ((seenEnv = env), 'D:/configured'),
    staleDirs: (dir) => ((scanned = dir), []),
  });
  prepareWindowsEnv({ Path: 'C:/Windows' }, d);
  assert.equal(scanned, 'D:/configured');
  assert.equal(seenEnv.CMAKE_GENERATOR, 'Ninja');
});

test('fallback target dir honours CARGO_TARGET_DIR', () => {
  assert.equal(fallbackTargetDir({ CARGO_TARGET_DIR: '/mlt' }, 'C:/repo'), resolve('C:/repo', 'src-tauri', '/mlt'));
  assert.equal(fallbackTargetDir({}, '/repo'), resolve('/repo', 'src-tauri', 'target'));
});
