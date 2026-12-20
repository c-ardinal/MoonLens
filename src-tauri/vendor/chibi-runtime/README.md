# chibi-runtime (vendored)

Japanese read-aloud of MoonLens (`src/speech/chibi`): chibi-yomi reads a
sentence (readings and pitch accent), chibi-tts speaks it. Pure Rust, CPU,
one thread.

- Source: https://github.com/simulacra-inc/chibi-runtime
  commit `507dfda5b07af1ec54b6f5025bcac07a820c4c99` (Apache-2.0, see `LICENSE`)
- Crates taken: `crates/core`, `crates/tts`, `crates/yomi` (as `core/`,
  `tts/`, `yomi/`), each with a manifest of its own instead of the
  workspace's.

## Changes from the source

- `web.rs` of `tts` and `yomi` (the WebAssembly bindings) removed, with
  their `mod web;`.
- `core/src/memory.rs`: the counting `#[global_allocator]` and its counters
  only in the WebAssembly build, so that linking the crate does not replace
  the allocator of the whole app.
- `core/src/integer.rs`: `Q4::tile_avx2`, the integer products of the
  4-bit weights with AVX2 on x86-64 CPUs that have it (chosen at run time).
  The sums are the same bit for bit as the portable `tile`; speech is about
  3.3 times as fast as with the SSE2 baseline of x86-64.

Lines changed for MoonLens are marked `MoonLens:` in the source.

`rustfmt.toml` turns rustfmt off for this directory: the source is not
rustfmt-formatted upstream, and keeping its layout keeps diffs against
upstream small.

## Models (`models/`)

Compiled into the app (`include_bytes!` in `src/speech/chibi/model.rs`).

| File | Repository | Revision | Size | SHA-256 |
|---|---|---|---|---|
| `chibi-tts-int4.gguf` | https://huggingface.co/simulacra-inc/chibi-tts (`chibi-runtime/chibi-tts-int4.gguf`) | `dbf18c4be44f3f77beb3187d861aacb60336462f` | 3,100,096 | `1679d028b8a70e3fe5838b1b96be94ec3f97dd375dfd7122b038b9cdd1004fe2` |
| `chibi-yomi-int4.gguf` | https://huggingface.co/simulacra-inc/chibi-yomi (`chibi-runtime/chibi-yomi-int4.gguf`) | `d76d99c3c193db5bdd3086cb1723e80fb70749fd` | 6,764,960 | `a3257c28c7c8666c9918bcd59e9865098d94382af58bb515198816bade85a873` |
| `words.tsv` | https://huggingface.co/simulacra-inc/chibi-yomi (`words.tsv`) | `d76d99c3c193db5bdd3086cb1723e80fb70749fd` | 193,974 | `81fe65501b38d1428b8b23b721163d4cd80a2add9789f30fa1b66f799c0e5c3e` |

Weights: Apache-2.0. The two voices (yamato, mio) were made with
Irodori-TTS (MIT) from text descriptions, not from a real person's voice.
Revisions and hashes are those of chibi-runtime's `js/catalog.mjs` at the
commit above.
