//! In-memory repairs and one-shot upgrades of the user's `config.toml`.
//!
//! Renamed and retired keys are declared in `rules.rs`; this module holds
//! what a declaration cannot express.

use super::schema::Settings;

/// Apply every repair; returns true when anything changed.
pub fn repair(s: &mut Settings) -> bool {
    restore_empty_chains(s)
}

/// A feature with a built-in engine never works with an empty chain (a
/// hand-edited `chain = []` makes it report "no provider" even with the
/// model downloaded). Put the bundled default chain back.
fn restore_empty_chains(s: &mut Settings) -> bool {
    let d = super::store::defaults().providers;
    let p = &mut s.providers;
    let mut changed = false;
    for (chain, default) in [
        (&mut p.translate, d.translate),
        (&mut p.ocr, d.ocr),
        (&mut p.asr, d.asr),
        (&mut p.explain, d.explain),
        (&mut p.summarize, d.summarize),
    ] {
        if chain.chain.is_empty() && !default.chain.is_empty() {
            chain.chain = default.chain;
            changed = true;
        }
    }
    changed
}

/// Format version of `config.toml`. Files written before versioning
/// count as 0. Bump it when a rule below must run exactly once.
pub const CONFIG_VERSION: u32 = 1;

/// One-shot upgrades for files older than [`CONFIG_VERSION`]. Unlike
/// [`repair`] these may change a value the user could
/// also have chosen, so they run only once per file.
pub fn migrate_versioned(s: &mut Settings, from: u32) -> bool {
    s.config_version = CONFIG_VERSION;
    // A file without the current format number gets it written once.
    from < CONFIG_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_chains_of_built_in_features_get_the_default_back() {
        let mut s: Settings = toml::from_str(include_str!("default.toml")).unwrap();
        s.providers.asr.chain.clear();
        s.providers.translate.chain.clear();
        assert!(repair(&mut s));
        assert_eq!(s.providers.asr.chain, ["whisper"]);
        assert_eq!(s.providers.translate.chain, ["llamacpp"]);
        assert!(!repair(&mut s));
    }

    #[test]
    fn the_format_version_is_written_once() {
        let mut s: Settings = toml::from_str(include_str!("default.toml")).unwrap();
        s.config_version = 0;
        assert!(migrate_versioned(&mut s, 0));
        assert_eq!(s.config_version, CONFIG_VERSION);
        assert!(!migrate_versioned(&mut s, CONFIG_VERSION));
    }
}
