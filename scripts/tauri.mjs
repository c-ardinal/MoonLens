#!/usr/bin/env node
// Tauri CLI の起動補助（`npm run tauri` / `tauri:dev` / `tauri:build` の実体）。
//
// Windows：llama.cpp の CMake ビルドを CI（ci-windows.yml）と同一の Ninja で実行。
// Visual Studio ジェネレーター（MSBuild）では vulkan-shaders-gen の
// ビルド手順とインストール手順が並列実行され、exe の生成前にインストールが
// 開始して失敗する場合が有る（タイミング依存、docs/development.md 参照）。
//
//   1. CMAKE_GENERATOR の指定済み → 無変更（利用者の指定を優先）
//   2. MSVC 環境の未読込 → vswhere で Visual Studio を検出し vcvars64.bat を読込
//   3. Ninja の検出（PATH、Visual Studio 同梱版を含む）→ CMAKE_GENERATOR=Ninja
//   4. 既存の CMake ビルド先が別ジェネレーター → 該当の out/build を削除
//      （ジェネレーター不一致の CMake エラーの回避。切替直後のみ llama.cpp を再ビルド）
//   いずれかの検出失敗時は従来動作（MSBuild）で起動し、導入方法を表示。
// Windows 以外：引数をそのまま Tauri CLI へ転送。
//
// 使用例：node scripts/tauri.mjs dev -- --profile fast

import { execFileSync, spawn } from 'node:child_process';
import { existsSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');

/** `set` の出力（`名前=値` の行）を環境変数の表へ変換。 */
export function parseSetOutput(text) {
  const env = {};
  for (const line of text.split(/\r?\n/)) {
    const i = line.indexOf('=');
    // 先頭が `=` の行（`=C:=C:\` 等、cmd 内部の変数）は対象外。
    if (i <= 0) continue;
    env[line.slice(0, i)] = line.slice(i + 1);
  }
  return env;
}

/** Windows の環境変数は大文字・小文字を無区別。既存の表記を維持して上書き。 */
export function mergeEnv(base, extra) {
  const out = { ...base };
  const keys = new Map(Object.keys(out).map((k) => [k.toUpperCase(), k]));
  for (const [k, v] of Object.entries(extra)) {
    const existing = keys.get(k.toUpperCase());
    if (existing && existing !== k) delete out[existing];
    out[k] = v;
    keys.set(k.toUpperCase(), k);
  }
  return out;
}

/** 大文字・小文字を無区別で環境変数を取得。 */
export function getEnv(env, name) {
  const key = Object.keys(env).find((k) => k.toUpperCase() === name.toUpperCase());
  return key === undefined ? undefined : env[key];
}

/** PATH 上の実行ファイルの検索（Windows の PATHEXT を考慮）。 */
export function findOnPath(name, env, exists = existsSync) {
  const dirs = (getEnv(env, 'PATH') ?? '').split(';').filter(Boolean);
  const exts = (getEnv(env, 'PATHEXT') ?? '.EXE;.CMD;.BAT').split(';').filter(Boolean);
  for (const dir of dirs) {
    for (const ext of ['', ...exts]) {
      const p = join(dir.replace(/^"|"$/g, ''), name + ext);
      if (exists(p)) return p;
    }
  }
  return null;
}

/** CMakeCache.txt の本文からジェネレーター名を取得。 */
export function cmakeGenerator(cacheText) {
  const m = /^CMAKE_GENERATOR:INTERNAL=(.*)$/m.exec(cacheText);
  return m ? m[1].trim() : null;
}

/**
 * ビルド先（CARGO_TARGET_DIR）内で、指定と異なるジェネレーターの CMake ビルド先
 * （`<プロファイル>/build/<crate>-<hash>/out/build`）の一覧。
 * ターゲット指定時の `<triple>/<プロファイル>/build/...` も対象。
 */
export function staleCMakeBuildDirs(targetDir, generator, fs = { existsSync, readFileSync, readdirSync }) {
  const subdirs = (p) => {
    try {
      return fs
        .readdirSync(p, { withFileTypes: true })
        .filter((d) => d.isDirectory())
        .map((d) => join(p, d.name));
    } catch {
      return [];
    }
  };
  const buildRoots = [];
  for (const a of subdirs(targetDir)) {
    buildRoots.push(join(a, 'build'));
    for (const b of subdirs(a)) buildRoots.push(join(b, 'build'));
  }
  const out = [];
  for (const br of buildRoots) {
    for (const crate of subdirs(br)) {
      const dir = join(crate, 'out', 'build');
      const cache = join(dir, 'CMakeCache.txt');
      if (!fs.existsSync(cache)) continue;
      const g = cmakeGenerator(fs.readFileSync(cache, 'utf8'));
      if (g && g !== generator) out.push(dir);
    }
  }
  return out;
}

/**
 * Windows 用の環境の準備。外部操作は deps 経由（テストで差替）。
 * 戻り値：{ env, notes }（notes は表示用の通知）。
 */
export function prepareWindowsEnv(env, deps) {
  const notes = [];
  if (getEnv(env, 'CMAKE_GENERATOR')) return { env, notes };

  let next = env;
  if (!getEnv(env, 'VCINSTALLDIR')) {
    const vcvars = deps.findVcvars(env);
    if (!vcvars) {
      notes.push(
        'Visual Studio（C++ ビルドツール）の未検出のため、従来の MSBuild でビルド。',
        '  llama.cpp のビルド失敗時は同一コマンドを再実行（docs/development.md 参照）。',
      );
      return { env, notes };
    }
    next = mergeEnv(env, deps.loadVcvars(vcvars));
  }

  if (!deps.findNinja(next)) {
    notes.push(
      'Ninja の未検出のため、従来の MSBuild でビルド。',
      '  導入：winget install Ninja-build.Ninja（導入後はターミナルを再起動）',
    );
    return { env, notes };
  }
  next = mergeEnv(next, { CMAKE_GENERATOR: 'Ninja' });

  const stale = deps.staleDirs(deps.targetDir(next), 'Ninja');
  for (const dir of stale) deps.remove(dir);
  if (stale.length > 0) {
    notes.push(`ジェネレーター切替のため CMake のビルド先 ${stale.length} 件を削除（初回のみ再ビルド）。`);
  }
  return { env: next, notes };
}

/** CARGO_TARGET_DIR、無指定時は既定の src-tauri/target（cargo metadata の失敗時の代替）。 */
export function fallbackTargetDir(env, repoRoot) {
  return resolve(repoRoot, 'src-tauri', getEnv(env, 'CARGO_TARGET_DIR') || 'target');
}

/**
 * Cargo の実際のビルド先。`[build] target-dir`（.cargo/config.toml）等の設定も
 * 反映するため cargo metadata で取得。
 */
function cargoTargetDir(env) {
  try {
    const out = execFileSync('cargo', ['metadata', '--format-version', '1', '--no-deps'], {
      cwd: join(root, 'src-tauri'),
      env,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
      maxBuffer: 64 * 1024 * 1024,
    });
    const dir = JSON.parse(out).target_directory;
    if (typeof dir === 'string' && dir) return dir;
  } catch {
    // 代替へ移行
  }
  return fallbackTargetDir(env, root);
}

function findVcvars(env) {
  const pf = getEnv(env, 'ProgramFiles(x86)') ?? 'C:\\Program Files (x86)';
  const vswhere = join(pf, 'Microsoft Visual Studio', 'Installer', 'vswhere.exe');
  if (!existsSync(vswhere)) return null;
  let install;
  try {
    install = execFileSync(
      vswhere,
      [
        '-latest',
        '-products',
        '*',
        '-requires',
        'Microsoft.VisualStudio.Component.VC.Tools.x86.x64',
        '-property',
        'installationPath',
      ],
      { encoding: 'utf8' },
    ).trim();
  } catch {
    return null;
  }
  if (!install) return null;
  const bat = join(install, 'VC', 'Auxiliary', 'Build', 'vcvars64.bat');
  return existsSync(bat) ? bat : null;
}

function loadVcvars(bat) {
  // chcp 65001：利用者名等の非 ASCII 文字を含む値の文字化け防止。
  const out = execFileSync('cmd.exe', ['/d', '/s', '/c', `"chcp 65001 >nul && "${bat}" >nul && set"`], {
    encoding: 'utf8',
    windowsVerbatimArguments: true,
    maxBuffer: 16 * 1024 * 1024,
  });
  return parseSetOutput(out);
}

/** Windows の実環境用の依存（検出・読込・削除）。 */
export function windowsDeps() {
  return {
    root,
    findVcvars,
    loadVcvars,
    findNinja: (e) => findOnPath('ninja', e),
    targetDir: cargoTargetDir,
    staleDirs: (dir, g) => staleCMakeBuildDirs(dir, g),
    remove: (dir) => rmSync(dir, { recursive: true, force: true }),
  };
}

function main() {
  const args = process.argv.slice(2);
  let env = process.env;
  if (process.platform === 'win32') {
    try {
      const r = prepareWindowsEnv({ ...process.env }, windowsDeps());
      env = r.env;
      for (const n of r.notes) console.warn(`[tauri.mjs] ${n}`);
      if (getEnv(env, 'CMAKE_GENERATOR') === 'Ninja') console.log('[tauri.mjs] CMake：Ninja でビルド');
    } catch (e) {
      console.warn(`[tauri.mjs] 環境準備の失敗のため、従来の MSBuild でビルド：${e?.message ?? e}`);
      env = process.env;
    }
  }

  const cli = createRequire(import.meta.url).resolve('@tauri-apps/cli/tauri.js');
  const child = spawn(process.execPath, [cli, ...args], { stdio: 'inherit', env, cwd: process.cwd() });
  // Ctrl+C はコンソール上の全プロセスへ到達。子プロセス（Tauri CLI）の終了処理を待機し、
  // 終了コードを継承。
  process.on('SIGINT', () => {});
  process.on('SIGTERM', () => child.kill('SIGTERM'));
  child.on('exit', (code) => process.exit(code ?? 1));
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
