//! Declarative upgrade rules for `config.toml`.
//!
//! When a setting is renamed or retired, or a provider id changes, add
//! one line here; `settings::validate` applies it to every user file at
//! load and tells the user what it changed. Rules are certain by
//! construction (a developer wrote them), so they run without asking.
//! Anything else wrong in the file (typos, wrong types, out-of-range
//! values, providers that are not registered) is only *proposed* to the
//! user; see `validate::check_schema` and `validate::check_providers`.
//!
//! Paths are dotted schema paths (`section.key`); provider ids may
//! contain dots and are matched whole.

/// A key that moved. The old value is kept unless the file already sets
/// the new key.
pub struct Renamed {
    pub from: &'static str,
    pub to: &'static str,
}

/// A key that no longer exists. `note` says why, for the log.
pub struct Removed {
    pub path: &'static str,
    pub note: &'static str,
}

/// A provider id that was replaced. Chains are rewritten; the old id's
/// `[providers.configs.<old>]` blob belonged to the old engine and is
/// dropped (the new id uses its defaults).
pub struct ProviderAlias {
    pub old: &'static str,
    pub new: &'static str,
    /// Limit to these task chains (`providers.<task>`); empty = every
    /// chain. A task-specific entry wins over a general one.
    pub tasks: &'static [&'static str],
}

pub struct Rules {
    pub renamed: &'static [Renamed],
    pub removed: &'static [Removed],
    pub provider_aliases: &'static [ProviderAlias],
}

/// Empty until the first public release changes a setting: rc.1 was
/// never published, so no user file holds an earlier format.
pub const RULES: Rules = Rules {
    renamed: &[],
    removed: &[],
    provider_aliases: &[],
};
