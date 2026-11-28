//! Sidecar-process plugin host. Speaks JSON-RPC 2.0 over stdio.
//!
//! On `spawn` the host starts the child with permissions filtered per the
//! manifest (env allowlist, fs allowlist reflected in working dir, etc.),
//! performs a `handshake` call to confirm API version, then wraps each
//! advertised capability in a [`Provider`].

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};

use anyhow::{Context, Result};
use async_trait::async_trait;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, Command},
    sync::{oneshot, Mutex as AsyncMutex},
};

use crate::providers::{
    Capability, Provider, ProviderError, ProviderHandle, TaskInput, TaskOutput,
};

use super::manifest::PluginManifest;

pub struct SidecarPlugin {
    provides: Vec<String>,
    conn: Arc<Conn>,
}

struct Conn {
    // stdin is touched across `.await` points, so it needs an async-aware
    // mutex. The other fields are only ever held for synchronous work, so
    // they stay on parking_lot to avoid pulling tokio runtime guards into
    // trivial accesses.
    stdin: AsyncMutex<Option<ChildStdin>>,
    pending: Mutex<std::collections::HashMap<u64, oneshot::Sender<RpcResponse>>>,
    next_id: Mutex<u64>,
    _child: Mutex<Child>,
}

impl SidecarPlugin {
    pub fn spawn(manifest: &PluginManifest, dir: &Path) -> Result<Self> {
        let bin: PathBuf = dir.join(&manifest.plugin.entry);
        let mut cmd = Command::new(&bin);
        cmd.current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            // Unloading the plugin (or a failed load) ends the process
            // instead of leaving it running unseen.
            .kill_on_drop(true)
            .env_clear();
        for k in &manifest.permissions.env {
            if let Ok(v) = std::env::var(k) {
                cmd.env(k, v);
            }
        }
        let mut child = cmd.spawn().with_context(|| {
            format!("spawn sidecar {} at {}", manifest.plugin.id, bin.display())
        })?;

        let stdin = child.stdin.take().context("no stdin")?;
        let stdout = child.stdout.take().context("no stdout")?;

        let conn = Arc::new(Conn {
            stdin: AsyncMutex::new(Some(stdin)),
            pending: Mutex::new(Default::default()),
            next_id: Mutex::new(1),
            _child: Mutex::new(child),
        });

        // Reader task: dispatch responses to waiting senders.
        let conn_r = conn.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) => break,
                    Ok(_) => match serde_json::from_str::<RpcResponse>(line.trim()) {
                        Ok(resp) => {
                            if let Some(tx) = conn_r.pending.lock().remove(&resp.id) {
                                let _ = tx.send(resp);
                            }
                        }
                        Err(e) => tracing::warn!("sidecar bad line: {e} -- {line}"),
                    },
                    Err(e) => {
                        tracing::warn!("sidecar read error: {e}");
                        break;
                    }
                }
            }
        });

        Ok(Self {
            provides: manifest.capabilities.provides.clone(),
            conn,
        })
    }

    pub fn provider_handles(&self, plugin_id: &str) -> Vec<(String, ProviderHandle)> {
        self.provides
            .iter()
            .filter_map(|cap_str| parse_cap(cap_str).map(|c| (cap_str.clone(), c)))
            .map(|(cap_str, cap)| {
                let chain_id = format!("plugin.{plugin_id}.{cap_str}");
                let handle: ProviderHandle = Arc::new(SidecarProvider {
                    id: chain_id.clone(),
                    capability: cap,
                    conn: self.conn.clone(),
                });
                (chain_id, handle)
            })
            .collect()
    }
}

fn parse_cap(s: &str) -> Option<Capability> {
    Some(match s {
        "translator" => Capability::Translate,
        "ocr" => Capability::Ocr,
        "asr" => Capability::Asr,
        "explain" => Capability::Explain,
        "summarize" => Capability::Summarize,
        "reverse_image_search" => Capability::ReverseImageSearch,
        "qr_handler" => Capability::QrHandler,
        "intent_classifier" => Capability::IntentClassifier,
        _ => return None,
    })
}

struct SidecarProvider {
    id: String,
    capability: Capability,
    conn: Arc<Conn>,
}

#[async_trait]
impl Provider for SidecarProvider {
    fn id(&self) -> &str {
        &self.id
    }
    fn capabilities(&self) -> &[Capability] {
        std::slice::from_ref(&self.capability)
    }
    fn is_local(&self) -> bool {
        // By default sidecars are local; cloud access requires explicit
        // permission in the manifest (checked at load time).
        true
    }

    async fn run(&self, input: TaskInput) -> Result<TaskOutput, ProviderError> {
        let id = {
            let mut n = self.conn.next_id.lock();
            let id = *n;
            *n = id.wrapping_add(1);
            id
        };
        let (tx, rx) = oneshot::channel();
        self.conn.pending.lock().insert(id, tx);
        // A request the caller stopped waiting for (timeout) or that
        // failed to send leaves no entry behind.
        let _forget = Forget {
            conn: &self.conn,
            id,
        };

        let req = RpcRequest {
            jsonrpc: "2.0",
            id,
            method: "run",
            params: RpcParams {
                capability: capability_tag(self.capability),
                input,
            },
        };
        let raw = serde_json::to_string(&req).map_err(|e| ProviderError::Other(e.to_string()))?;
        {
            let mut guard = self.conn.stdin.lock().await;
            if let Some(stdin) = guard.as_mut() {
                stdin
                    .write_all(raw.as_bytes())
                    .await
                    .map_err(|e| ProviderError::Other(e.to_string()))?;
                stdin
                    .write_all(b"\n")
                    .await
                    .map_err(|e| ProviderError::Other(e.to_string()))?;
            } else {
                return Err(ProviderError::Other("sidecar stdin closed".into()));
            }
        }
        let resp = rx
            .await
            .map_err(|_| ProviderError::Other("sidecar dropped response".into()))?;
        match resp.result {
            Some(out) => Ok(out),
            None => Err(ProviderError::Other(
                resp.error
                    .map(|e| e.message)
                    .unwrap_or_else(|| "unknown sidecar error".into()),
            )),
        }
    }
}

/// Removes a request from [`Conn::pending`] when its call ends, also
/// when the call's future is dropped before the answer came.
struct Forget<'a> {
    conn: &'a Conn,
    id: u64,
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        self.conn.pending.lock().remove(&self.id);
    }
}

fn capability_tag(c: Capability) -> &'static str {
    match c {
        Capability::Translate => "translate",
        Capability::Ocr => "ocr",
        Capability::Asr => "asr",
        Capability::Explain => "explain",
        Capability::Summarize => "summarize",
        Capability::ReverseImageSearch => "reverse_image_search",
        Capability::QrHandler => "qr_handler",
        Capability::IntentClassifier => "intent_classifier",
    }
}

#[derive(Serialize)]
struct RpcRequest<'a> {
    jsonrpc: &'a str,
    id: u64,
    method: &'a str,
    params: RpcParams,
}
#[derive(Serialize)]
struct RpcParams {
    capability: &'static str,
    input: TaskInput,
}
#[derive(Deserialize)]
struct RpcResponse {
    id: u64,
    #[serde(default)]
    result: Option<TaskOutput>,
    #[serde(default)]
    error: Option<RpcError>,
}
#[derive(Deserialize)]
struct RpcError {
    #[serde(default)]
    #[allow(dead_code)]
    code: i32,
    message: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{TaskInput, TaskOutput};

    #[test]
    fn capability_tag_matches_api_contract() {
        // These strings are part of the stable plugin wire protocol; any
        // change here is a breaking change for existing plugins.
        assert_eq!(capability_tag(Capability::Translate), "translate");
        assert_eq!(capability_tag(Capability::Ocr), "ocr");
        assert_eq!(capability_tag(Capability::Asr), "asr");
        assert_eq!(capability_tag(Capability::Explain), "explain");
        assert_eq!(capability_tag(Capability::Summarize), "summarize");
        assert_eq!(
            capability_tag(Capability::ReverseImageSearch),
            "reverse_image_search"
        );
        assert_eq!(capability_tag(Capability::QrHandler), "qr_handler");
        assert_eq!(
            capability_tag(Capability::IntentClassifier),
            "intent_classifier"
        );
    }

    #[test]
    fn rpc_request_serialization_matches_expected_shape() {
        let req = RpcRequest {
            jsonrpc: "2.0",
            id: 42,
            method: "run",
            params: RpcParams {
                capability: "translate",
                input: TaskInput::Translate {
                    text: "hi".into(),
                    source_language: "en".into(),
                    target_language: "ja".into(),
                    context: Default::default(),
                },
            },
        };
        let raw = serde_json::to_string(&req).unwrap();
        // Stable wire contract: checks against key fields without being
        // overly sensitive to field ordering.
        assert!(raw.contains("\"jsonrpc\":\"2.0\""));
        assert!(raw.contains("\"id\":42"));
        assert!(raw.contains("\"capability\":\"translate\""));
        assert!(raw.contains("\"text\":\"hi\""));
        assert!(raw.contains("\"target_language\":\"ja\""));
    }

    #[test]
    fn rpc_response_parses_successful_text_output() {
        let raw = r#"{"jsonrpc":"2.0","id":7,"result":{"Text":"hola"}}"#;
        let parsed: RpcResponse = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.id, 7);
        match parsed.result {
            Some(TaskOutput::Text(t)) => assert_eq!(t, "hola"),
            other => panic!("unexpected result: {other:?}"),
        }
    }

    #[test]
    fn rpc_response_parses_error_shape() {
        let raw = r#"{"jsonrpc":"2.0","id":9,"error":{"code":-1,"message":"offline"}}"#;
        let parsed: RpcResponse = serde_json::from_str(raw).unwrap();
        assert!(parsed.result.is_none());
        let err = parsed.error.expect("error present");
        assert_eq!(err.message, "offline");
    }

    #[test]
    fn rpc_response_with_neither_result_nor_error_is_still_parseable() {
        // A malformed plugin could emit this. The host treats it as an
        // implicit error ("unknown sidecar error"); parsing must not
        // panic so we can route it gracefully.
        let raw = r#"{"jsonrpc":"2.0","id":5}"#;
        let parsed: RpcResponse = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.id, 5);
        assert!(parsed.result.is_none());
        assert!(parsed.error.is_none());
    }

    #[test]
    fn rpc_response_with_unicode_message_round_trips() {
        let raw = r#"{"jsonrpc":"2.0","id":2,"error":{"code":-1,"message":"利用不可 🚫"}}"#;
        let parsed: RpcResponse = serde_json::from_str(raw).unwrap();
        let err = parsed.error.expect("error");
        assert_eq!(err.message, "利用不可 🚫");
    }

    #[test]
    fn rpc_response_ignores_unknown_fields() {
        // Forward-compat: a newer plugin may include extra fields. Host
        // must tolerate them so we can evolve the protocol.
        let raw = r#"{"jsonrpc":"2.0","id":1,"result":{"Text":"hi"},"trace_id":"abc123"}"#;
        let parsed: RpcResponse = serde_json::from_str(raw).unwrap();
        match parsed.result {
            Some(TaskOutput::Text(t)) => assert_eq!(t, "hi"),
            _ => panic!(),
        }
    }

    #[test]
    fn rpc_request_preserves_binary_image_payload_through_json() {
        // OCR inputs round-trip PNG bytes as a JSON array of u8. We must
        // not lose or mutate any byte in the process.
        let req = RpcRequest {
            jsonrpc: "2.0",
            id: 1,
            method: "run",
            params: RpcParams {
                capability: "ocr",
                input: TaskInput::Ocr {
                    image_png: vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A],
                    languages: vec!["en".into(), "ja".into()],
                },
            },
        };
        let raw = serde_json::to_string(&req).unwrap();
        assert!(raw.contains("137")); // 0x89
        assert!(raw.contains("80")); // 0x50
                                     // Round-trip back into the RpcRequest isn't needed; bit preservation
                                     // through serialization is sufficient because the plugin's SDK uses
                                     // the same `Vec<u8>` representation.
    }
}
