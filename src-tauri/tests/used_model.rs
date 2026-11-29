//! A result names the model of the provider instance that produced it,
//! not one read from the settings afterwards.

use std::{collections::HashMap, sync::Arc};

use async_trait::async_trait;
use moonlens_lib::{
    pipeline::Pipeline,
    providers::{
        Capability, Provider, ProviderError, ProviderHandle, TaskInput, TaskOutput,
        TranslateContext,
    },
    settings::{
        schema::{Settings, TaskChain},
        SettingsStore,
    },
    storage::Storage,
};

/// Echoes the text; `label` is the model it claims to run (`None`: a
/// provider with no model to name).
struct Named {
    id: &'static str,
    label: Option<&'static str>,
    fails: bool,
}

#[async_trait]
impl Provider for Named {
    fn id(&self) -> &str {
        self.id
    }
    fn capabilities(&self) -> &[Capability] {
        &[Capability::Translate]
    }
    fn is_local(&self) -> bool {
        true
    }
    fn model_label(&self) -> Option<&str> {
        self.label
    }
    async fn run(&self, input: TaskInput) -> Result<TaskOutput, ProviderError> {
        if self.fails {
            return Err(ProviderError::NotInstalled("missing".into()));
        }
        let TaskInput::Translate { text, .. } = input else {
            unreachable!()
        };
        Ok(TaskOutput::Text(text))
    }
}

fn pipeline(providers: Vec<Named>) -> Pipeline {
    let tmp = tempfile::tempdir().unwrap();
    let store = SettingsStore::load_from(tmp.path().join("config.toml")).unwrap();
    let mut s = Settings::default();
    s.providers.translate = TaskChain {
        chain: providers.iter().map(|p| p.id.to_string()).collect(),
        timeout_ms: 1000,
        ..TaskChain::default()
    };
    store.save(s).unwrap();
    std::mem::forget(tmp);
    let providers: HashMap<String, ProviderHandle> = providers
        .into_iter()
        .map(|p| (p.id.to_string(), Arc::new(p) as ProviderHandle))
        .collect();
    Pipeline::with_providers(
        Arc::new(store),
        Arc::new(Storage::open_in_memory().unwrap()),
        providers,
    )
}

fn translate() -> TaskInput {
    TaskInput::Translate {
        text: "hello".into(),
        source_language: "en".into(),
        target_language: "ja".into(),
        context: TranslateContext::default(),
    }
}

#[tokio::test]
async fn the_result_names_the_model_of_the_provider_that_answered() {
    // The first translator is missing: the second one answers, and its
    // model is the one named.
    let p = pipeline(vec![
        Named {
            id: "first",
            label: Some("Model A"),
            fails: true,
        },
        Named {
            id: "second",
            label: Some("Model B"),
            fails: false,
        },
    ]);
    let res = p.run(Capability::Translate, translate()).await.unwrap();
    assert_eq!(res.used_provider, "second");
    assert_eq!(res.used_model.as_deref(), Some("Model B"));
}

#[tokio::test]
async fn a_provider_without_a_model_names_none() {
    let p = pipeline(vec![Named {
        id: "plain",
        label: None,
        fails: false,
    }]);
    let res = p.run(Capability::Translate, translate()).await.unwrap();
    assert_eq!(res.used_model, None);
}
