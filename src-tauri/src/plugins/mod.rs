//! Plugin subsystem.
//!
//! Two flavors coexist:
//!
//! - **WASM Component plugins** via `wasmtime` + the Component Model. These
//!   are sandboxed, cross-platform, and can be written in any language that
//!   can target a WIT interface. Good for pure computation (custom
//!   translators, intent classifiers, OCR post-processors).
//! - **Sidecar plugins** run as child processes and speak JSON-RPC over
//!   stdio. Good for things that need OS privileges (audio capture, GPU
//!   inference) or heavy native deps.
//!
//! Both expose the same [`crate::providers::Provider`] trait so the pipeline
//! does not care about the transport.

pub mod installer;
pub mod manifest;
pub mod registry;
pub mod sidecar_host;
pub mod signature;
#[cfg(test)]
mod tests;
pub mod updates;
pub mod wasm_host;

pub use manifest::{PluginKind, PluginManifest};

/// Whether the plugin subsystem is offered at all. Currently off: no
/// evaluation plugin exists yet, so the feature stays hidden until it has
/// been evaluated (owner's call, 2026-11-28). While off, the app-facing
/// registry ([`PluginRegistry::load`]) scans nothing and never loads a
/// plugin, even one that `config.toml` marks as enabled; install, enable
/// and update-check commands are refused; the UI hides every entry point
/// (`src/lib/extensions.ts`, `EXTENSIONS_ENABLED`). Code and tests are
/// kept for when it is turned back on.
pub const PLUGINS_ENABLED: bool = false;
pub use registry::{PluginDescriptor, PluginRegistry};
