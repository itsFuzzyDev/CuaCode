//! A setting chosen on a screen, as the worker is told it: for this chat, or for all of them.

use serde_json::{Value, json};

use crate::models::readable;
use crate::session::Snapshot;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Setting {
    Provider,
    Model,
    Effort,
    Permissions,
}

/// The keys of every list that sets one.
pub const KEYS: &str = "enter for all chats, tab for this chat only";

/// What is said beside a value that is this chat's alone.
pub const ALONE: &str = "this chat only";

/// The mode that never asks is `off` on the wire and in the config, and yolo on screen.
pub const YOLO: &str = "yolo";

/// What a permission mode is called on screen.
pub fn mode_name(mode: &str) -> &str {
    if mode == "off" { YOLO } else { mode }
}

/// The worker's word for a mode that was typed, under either of its names.
pub fn mode(typed: &str) -> Option<&'static str> {
    ["ask", "auto", "bypass", "off"].into_iter().find(|mode| *mode == typed || mode_name(mode) == typed)
}

/// Typed after a value, it is for this chat only: `/permissions off -s`. The worker reads
/// it off its own commands, and this is for the ones a screen answers itself.
pub fn scoped(arg: &str) -> (&str, bool) {
    match arg.strip_suffix("-s") {
        Some(value) if value.ends_with(char::is_whitespace) => (value.trim_end(), true),
        _ => (arg, false),
    }
}

/// The worker's word for who a choice is for.
pub fn scope(here: bool) -> &'static str {
    if here { "chat" } else { "all" }
}

impl Setting {
    /// The command that makes the choice, and its fields. A model belongs to the provider it
    /// was listed for, which nothing else needs.
    pub fn choose(self, value: &str, provider: &str, here: bool) -> (&'static str, Value) {
        let scope = scope(here);
        match self {
            Setting::Provider => ("provider.use", json!({ "name": value, "scope": scope })),
            Setting::Model => ("provider.set", json!({ "name": provider, "model": value, "scope": scope })),
            Setting::Effort => ("session.effort", json!({ "effort": value, "scope": scope })),
            Setting::Permissions => ("permission.mode", json!({ "mode": value, "scope": scope })),
        }
    }

    /// What it is on now, with a word when that is only so in this chat.
    pub fn now(self, snap: &Snapshot) -> String {
        let (key, value) = match self {
            Setting::Provider => ("provider", snap.provider.clone()),
            Setting::Model => ("model", readable(&snap.model)),
            Setting::Effort => ("effort", snap.effort.to_lowercase()),
            Setting::Permissions => ("mode", mode_name(&snap.mode).to_string()),
        };
        if value.is_empty() || !snap.own.iter().any(|own| own == key) { value } else { format!("{value}, {ALONE}") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_says_who_it_is_for() {
        assert_eq!(Setting::Model.choose("m", "p", true), ("provider.set", json!({ "name": "p", "model": "m", "scope": "chat" })));
        assert_eq!(Setting::Permissions.choose("off", "", false), ("permission.mode", json!({ "mode": "off", "scope": "all" })));
    }

    #[test]
    fn the_mode_that_never_asks_has_two_names() {
        assert_eq!((mode("yolo"), mode("off"), mode("ask"), mode("sideways")), (Some("off"), Some("off"), Some("ask"), None));
        assert_eq!((mode_name("off"), mode_name("auto")), ("yolo", "auto"));
        assert_eq!(Setting::Permissions.now(&Snapshot { mode: "off".into(), ..Snapshot::default() }), "yolo");
    }

    #[test]
    fn only_a_word_of_its_own_makes_it_this_chats() {
        assert_eq!(scoped("off -s"), ("off", true));
        assert_eq!(scoped("off"), ("off", false));
        assert_eq!(scoped("off-s"), ("off-s", false));
    }

    #[test]
    fn a_value_says_when_it_is_this_chats_alone() {
        let snap = Snapshot { model: "m".into(), mode: "ask".into(), own: vec!["model".into()], ..Snapshot::default() };
        assert_eq!(Setting::Model.now(&snap), format!("m, {ALONE}"));
        assert_eq!(Setting::Permissions.now(&snap), "ask");
        assert_eq!(Setting::Provider.now(&snap), "");
    }
}
