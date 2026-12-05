# CI & Release Build Policy

This document captures decisions about **what CI builds and what is
built locally**, why the split is shaped the way it is, and how to
revert budget-saving workarounds once constraints lift. It is the
companion to `RELEASING.md` (which covers the tag flow itself) and
sits a layer above `.github/workflows/{ci-build,release-app}.yml`.

## Context: free-tier minute budget

GitHub Actions free tier allocates **2000 minutes / month** for
private repositories. On a shared account those minutes must cover
MoonLens plus every other project the owner maintains. The budget is
the binding constraint on CI design — correctness is a given; cost
shapes the workflow layout.

## Billing multipliers

Minutes are **not charged at wall-clock 1:1**. OS multipliers on
GitHub-hosted runners:

| Runner             | Multiplier | Typical MoonLens build | Billing minutes |
| ------------------ | :--------: | ---------------------: | --------------: |
| `ubuntu-latest`    | ×1         | ~18 min                | ~18             |
| `windows-latest`   | ×2         | ~30 min                | ~60             |
| `macos-14` (ARM)   | **×10**    | ~7 min                 | **~70**         |

A naive 3-platform matrix therefore costs ~148 billing minutes per
run, **macOS dominates even though its wall-clock is fastest**. One
full run ≈ 7.4% of the monthly free budget. Every merge + tag cycle
that naively rebuilds on all three runners eats ~15%. Under 10 cycles
per month the budget is gone.

This is the single number that drives every decision below.

## CI tier design (`.github/workflows/ci-build.yml`)

### Default: Linux only

Every PR (any base branch) and every push to `main` / `release` runs
on `ubuntu-latest` only. Rationale:

- Linux catches ~95% of regressions. Platform-specific bugs (xcap
  Linux backends, cpal WASAPI vs CoreAudio vs PulseAudio, Windows
  `link.exe` quirks) surface at the **release tag build**, not at
  merge time. Merge-time platform parity was not worth the 7× cost.
- `cargo fmt`, `clippy -D warnings`, the 269-test suite, and the
  WASM Component fixture all run on Linux end-to-end.
- macOS-specific code paths (CoreGraphics permission detection) are
  gated by `#[cfg(target_os = "macos")]` and do not compile on
  Linux; the remaining Mac-only surface is small enough that
  breakage would be caught during local dev on a Mac.

### Triggers: PR-driven, not push-driven

Pushes to feature branches (`claude/**`, `feature/**`, ...) do **not**
trigger CI on their own; the branch's PR does. Previously a push to a
branch with an open PR ran the full suite twice (once for `push`, once
for `pull_request`), doubling cost for the most frequent event. To
check a branch that has no PR yet, run the workflow manually
(`Actions → build → Run workflow`, pick the branch).

### Jobs

All jobs run in parallel; the slowest one sets the wall-clock time:

- `changes` (~10 s): which parts a PR touches, from the diff between the
  merge commit and its first parent (the base branch).
- `frontend` (~2 min): copy / i18n / ESLint lints, `npm run check`
  (svelte-check), `npm test` (vitest), `npm run build` (production vite
  build). Always runs: it is cheap and the lints also read Rust sources.
- `ui-audit` (~3-4 min per shard): the headless-Chromium UI audits
  (`scripts/ui-audit/`), split into shards of similar recorded length.
  Each shard builds the app itself instead of waiting for `frontend`.
  The main-window overflow audit is split by text size. Rebalance the
  shards when one grows past ~4 min.
- `rust` (~8 min warm): `cargo fmt --check` on all four crates, `clippy
  --locked -D warnings` and `cargo test --locked` for `src-tauri`,
  the plugin SDK and both SDK examples. `--locked` fails the run if a
  `Cargo.toml` change was pushed without the matching `Cargo.lock`.

### Skipping untouched parts (PRs only)

- `ui-audit` runs when the PR touches `src/`, `static/`, `locales/`,
  `scripts/ui-audit/`, the Vite plugin `scripts/locale-names-plugin.mjs`
  or the Vite / Svelte / Tailwind / PostCSS / TypeScript configs.
- `rust` runs when the PR touches `src-tauri/`, `plugin-sdk/`, `locales/`
  or the Rust toolchain file.
- `package.json`, `package-lock.json` and `ci-build.yml` run everything:
  a dependency or workflow change can shift any result.
- Pushes to `main` / `develop` / `release` and manual runs always run
  everything. No status check is required by the branch rulesets, so a
  skipped job does not block a merge.

The Rust cache (`Swatinem/rust-cache`) is only **written** by runs on
`develop` / `main` / `release`; PR runs restore from it. This keeps the
10 GB repo cache quota from being churned by every PR. A PR run can
read caches of its base branch (and of the default branch) only, so
the base of feature PRs, `develop`, must be one of the writers:
`ci-build.yml` saves the Linux cache on every push to `develop`, and
`ci-windows.yml` runs its `rust` job on every push to `develop` (and
weekly on the default branch, building `develop`) to save the Windows
one (compiled dependencies and the Vulkan SDK). Its develop pushes wait
for each other instead of cancelling, so the cache writer finishes.

### On-demand matrix expansion

`workflow_dispatch` exposes an `all_platforms: boolean` input. When
set true the `rust` job fans out to Linux + Windows + macOS. Use cases:

- Pre-tag smoke test: cross-platform sanity before cutting an `rc`.
- Investigation: a Linux-green PR suspected of platform-specific
  regression.

### Windows on native-code PRs (`.github/workflows/ci-windows.yml`)

The "Run workflow" button only shows for workflows on the default
branch (`main`), which carries no code, so `workflow_dispatch` above is
not reachable from the UI in practice. PRs that touch the bundled
llama.cpp or the Rust dependency graph (`Cargo.toml` / `Cargo.lock`,
`build.rs`, `src-tauri/.cargo/**`, the local LLM provider files) run a
Windows clippy + test job automatically. Other PRs stay Linux-only.

The real-desktop `lens e2e (windows)` job (screen → OCR → translation,
speech → subtitles, release app start; 30+ minutes) is too heavy for
every PR. It runs only on PRs into `main` / `release`, on PRs carrying
the `lens-e2e` label and on manual runs; elsewhere it is skipped (a
skipped job satisfies a required check). Add the label to a `develop`
PR that changes capture, OCR or subtitle code and needs the check
before merge; the label counts from the next push.

`e2e-unix.yml` runs the same checks on macOS (hosted Apple silicon
runner) and Linux (Xvfb, X11) under the same rule. `lens-e2e` runs all
three platforms; `lens-e2e:linux` / `lens-e2e:macos` run one of the two
only (adding either label starts the run at once). Neither runner has a
usable GPU, so translation runs on the CPU, and Wayland, the macOS
permission dialogs and real audio devices still need a real machine.

### Concurrency

`cancel-in-progress: true` on every ref **except** `main` / `release`.
Rapid pushes to a feature branch and force-pushes to a PR cancel
superseded runs so minutes aren't burned on stale commits. Runs on
`main` / `release` complete so merge-time history stays queryable.

### `paths-ignore`

`**.md` (includes `CHANGELOG.md`), `docs/**`, `LICENSE` do not trigger CI. The
burst of doc-only commits near a release cycle is free.

## Changelog check (`.github/workflows/ci-changelog.yml`)

Every PR, docs-only ones included: validates the fragments in
`changelog.d/` and rejects entries added to `CHANGELOG.md` outside a
release fold. Node only, no installs (~10 s).

## Dependency audit (`.github/workflows/ci-audit.yml`)

`cargo audit` (all four crates) and `npm audit` run every Monday, on
demand, and on PRs that change a lockfile or manifest. No compile, so
a run costs ~2 billing minutes. Vulnerability advisories fail the run;
"unmaintained" / "unsound" notices are warnings. Runtime npm deps fail
on moderate+, dev-only tooling is reported but never fails. The weekly
schedule matters because advisories are published after merge: a
lockfile that was clean last month can be vulnerable today.

GitHub Actions versions are bumped by Dependabot (`.github/dependabot.yml`),
grouped into one monthly PR against `release`, so it costs one CI run.

## Release build split (`.github/workflows/release-app.yml`)

`workflow_dispatch` (re-running a release for an existing tag) checks
out **the tag**, not the branch the run was started from.

### Linux + Windows in CI

**Trigger**: any `v*` tag push, e.g. `v0.1.0-rc.1`.

**What runs**: `guard` (tag-branch hygiene warning + version preflight)
and a `build` matrix of Linux (`.deb` / `.AppImage` / `.rpm`, via
`tauri-apps/tauri-action@v0`) and Windows (portable zip, see below).
Both attach to the **draft** release the `guard` job created, every
file named `MoonLens_<version>_<platform>_<arch>.<ext>` (platform
`windows` / `apple-mac` / `intel-mac` / `linux`, arch `x64` / `arm64`;
`scripts/release-assets.mjs`). No tests, no clippy — this
workflow exists to **bundle**, not to verify. Verification happens
earlier in `ci-build.yml` / `ci-windows.yml` on the same commit.

Windows used to be built on the developer's machine to save its ×2
minutes. One Windows bundle is ~70 billing minutes cold and ~40 with
a warm cache (see the measurements below), a few percent of the monthly free tier per tag,
and nothing at all once the repository is public (Actions minutes on
public repositories are free). Building in CI also means the shipped
package comes from a clean, reproducible environment.

### Windows: portable zip, no installer

Windows ships as `MoonLens_<version>_windows_x64.zip` only: unpack
anywhere, start `MoonLens.exe`. There is no `.msi` / NSIS `setup.exe`.
The executable needs no installed files or registry entries; settings,
history and models stay in the per-user app folders
(`%APPDATA%` / `%LOCALAPPDATA%\io.moonlens.app`), so replacing the
folder with a newer version keeps them.

- Build: `tauri build --no-bundle`, then `scripts/portable-zip.mjs`
  (executable renamed to `MoonLens.exe`, `LICENSE`,
  `THIRD_PARTY_LICENSES.html`, `README.txt`).
- No installer means nothing installs the WebView2 runtime. Windows 11
  includes it; where it is missing, the app says so at start-up and
  offers Microsoft's download page (`src-tauri/src/webview2.rs`).

### Windows build speed

- **sccache** (Actions cache backend, PR runs only) wraps the C/C++ compiler for
  llama.cpp / whisper.cpp (CMake's `CMAKE_<LANG>_COMPILER_LAUNCHER`)
  and `rustc` (`RUSTC_WRAPPER`). Not cached: our own crate, the
  `lto = true` / `codegen-units = 1` link, Vulkan shader compilation
  (`glslc`) and the bundler. The release profile is not relaxed for CI:
  CI ships the same binary a local `tauri build` produces.
- `rust-cache` keeps only `~/.cargo` (registry + the llama-cpp-rs git
  checkout with its llama.cpp submodule), not the target dir.
- Ninja, an MSVC developer shell and a short `CARGO_TARGET_DIR`
  (`D:/t`, MAX_PATH) as in `ci-windows.yml`.
- **Cache scope**: Actions caches are per ref. A new push to the same
  PR reuses its cache (91-100 % hits); a tag can only read its own and
  the default branch's (`main`) caches and never hit, so tag builds run
  without sccache: its hundreds of entries only pushed the develop Rust
  caches out of the 10 GB repository quota.
- **PR caches** are deleted when the PR is closed
  (`ci-cache-cleanup.yml`): no other ref can read them.

Measured (windows-latest, 4 vCPU, PR dry run, 2026-11-18):

| Run                       | Job wall-clock | Billing min | Breakdown |
| ------------------------- | -------------: | ----------: | --------- |
| Cold (empty caches)       | 34 min         | ~70         | setup 1.5, licences 3.3, cargo build 27, bundle 1.3 |
| Warm (same ref, cached)   | 19 min         | ~40         | setup 1.7, licences 2.3, cargo build 14, bundle 1.0 |

sccache: the cold run stored 931 compilations (347 C/C++, 584 Rust);
the warm run hit 92.9 % (C/C++ 99.7 %). The remaining ~14 min is what
no cache covers: bin / proc-macro / cdylib crates and build scripts,
our own crate, the fat-LTO link and Vulkan shader generation.

### Package builds on PRs

Label a PR `installer:windows` (portable zip) and/or `installer:macos`
(dmg) to build those packages from its head (no release, nothing
published). They are kept as run artifacts for 7 days
(`moonlens-windows-portable`, holding the unpacked `MoonLens/` folder,
and `moonlens-macos-installers` on the run's summary page). Use it for test
builds of unreleased work and to dry-run changes to `release-app.yml`.
Each new push to a labelled PR rebuilds; without a label every job
is skipped and no runner is taken.

### macOS installers

The repository is public, so Actions minutes are free and the ×10
macOS multiplier no longer applies. Since `v0.1.0-rc.1` every tag also
builds `macos-latest` (Apple silicon, `app,dmg`); on a PR, label
`installer:macos` (see above).

Intel Macs: label a PR `installer:macos-intel` to build an x86_64 dmg
on `macos-15-intel` (artifact `moonlens-macos-intel-installers`). A test
build for checking on an Intel Mac only: tags never build it and the
release ships Apple silicon only. ONNX Runtime has no Intel Mac build,
so OCR there runs on rten.

- Ad-hoc signed (`bundle.macOS.signingIdentity: "-"`): Gatekeeper asks
  once ("Open Anyway"), no "damaged" error. Apple secrets, when added,
  are exported only if non-empty and replace the ad-hoc identity.
- `src-tauri/Info.plist` declares `NSMicrophoneUsageDescription`;
  macOS kills an app that opens an input device without it.
- Intel Macs are not built (add `x86_64-apple-darwin` if needed).

## Per-cycle cost budget

Targeted cost for a typical release cycle under the current policy:

| Step                                        | Billing min |
| ------------------------------------------- | ----------: |
| PR push × ~5 iterations (PR-only, no dup)   |     ~90    |
| PR merge into `release`                     |      ~18    |
| Tag `vX.Y.Z-rc.N` → Linux + Windows bundles |  ~25 + ~70  |
| PR merge `release → main` + tag `vX.Y.Z`    |      ~43    |
| **Total per cycle**                          | **~176**   |

Compared to the pre-optimization baseline (~300–400 min per cycle
with 3-platform matrix on every push and full release build on every
tag), this is a 2–3× reduction. Headroom for 8–10 full cycles per
month within the free tier.

## Local responsibilities vs CI

A clear split of what must pass on the dev machine before a push
vs. what CI gates:

| Check                                       | Dev machine | CI (Linux) |
| ------------------------------------------- | :---------: | :--------: |
| `cargo fmt --check` (all 4 crates)          |      ✓      |     ✓      |
| `cargo clippy -D warnings` (all 4 crates)   |      ✓      |     ✓      |
| `cargo test --lib`                          |      ✓      |     ✓      |
| `cargo test --tests`                        |      ✓      |     ✓      |
| `npm run check`                             |      ✓      |     ✓      |
| `npm test` (vitest)                         |      ✓      |     ✓      |
| `npm run build` (vite production build)     |      ✓      |     ✓      |
| `npm run tauri:dev` smoke test              |      ✓      |            |
| Windows portable zip                        |             | ✓ (tag)    |
| `.deb` / `.AppImage` / `.rpm`               |             | ✓ (tag)    |
| `.dmg`                                      |             | ✓ (tag)    |

CI is the authoritative Linux gate and builds the Windows package;
the dev machine is the authoritative Windows smoke test. macOS is
built on tags only, with no test gate.

## Skip-CI etiquette

When pushing a commit that is genuinely not worth a CI run (WIP
intermediate, formatting-only if `paths-ignore` doesn't cover it,
branch housekeeping), include `[skip ci]` in the commit subject.
GitHub honors this to avoid spending minutes. Use sparingly and never
on commits that cross a merge boundary.

## When to reconsider this policy

Triggers for revisiting:

- Switch to a paid GitHub plan or self-hosted runner → remove the
  Linux-only caps across the board.
- A platform-specific regression ships → tighten by re-enabling that
  platform in `ci-build.yml` for PRs at least.
- macOS user onboards → make macOS local build the new default (as
  with Windows today) and keep `.dmg` out of CI.
- Contributor count grows beyond solo → PR gating on all 3
  platforms becomes more defensible, since regressions land faster
  than one person can review.

## Appendix: quick math

Derived numbers referenced throughout:

```
macOS   billing = wall × 10
Windows billing = wall × 2
Linux   billing = wall × 1

3-platform matrix at observed MoonLens build times:
   7 × 10 + 30 × 2 + 18 × 1 = 70 + 60 + 18 = 148 min per run

Free tier: 2000 min/month
   148 min  ≈ 7.4 %  per full 3-platform run
   18 min   ≈ 0.9 %  per Linux-only run
```
