//! The list of models to choose from: a few that come first, a row for the rest, and the
//! effort, which is set in the same place.

use serde_json::Value;

use crate::steps::amount;

/// What the row for the rest is worth, where another row has its model's name.
pub const MORE: &str = "\u{0}more";

/// Fewer than this are not worth a row of their own.
const FOLD: usize = 3;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub id: String,
    /// `  1m context, sees images`.
    pub said: String,
    pub now: bool,
    /// Whether it takes pictures, when that is known.
    pub sees: Option<bool>,
    thinks: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Models {
    /// The few that come first, and then the others.
    pub all: Vec<Model>,
    first: usize,
    open: bool,
    efforts: Vec<String>,
    was: Option<usize>,
    effort: Option<usize>,
}

impl Models {
    /// The worker's `models` reply, for a chat on this effort.
    pub fn of(data: &Value, effort: &str) -> Models {
        let words = |key: &str| -> Vec<&str> {
            data.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect()
        };
        let word = |key: &str| data.get(key).and_then(Value::as_str).unwrap_or("");
        let (names, blind, active, default) = (words("models"), words("blind"), word("active"), word("default"));
        let info = |id: &str, key: &str| data.get("info").and_then(|i| i.get(id)?.get(key));
        let window = |id: &str| info(id, "window").and_then(Value::as_i64).filter(|n| *n > 0);
        let sized = names.iter().any(|id| window(id).is_some());
        let model = |id: &str| {
            let is = |key: &str| info(id, key).and_then(Value::as_bool);
            let sees = is("sees").or(blind.contains(&id).then_some(false));
            let mut said: Vec<String> = Vec::new();
            match window(id) {
                Some(n) => said.push(format!("{:>4} context", amount(n))),
                None if sized => said.push(" ".repeat(12)),
                None => {}
            }
            said.extend(sees.map(|sees| if sees { "sees images" } else { "text only" }.to_string()));
            said.extend((is("tools") == Some(false)).then(|| "no tools".to_string()));
            // Worth saying only while this chat is on another.
            said.extend((id == default && id != active).then(|| "your default".to_string()));
            let said = said.join("  ").trim_end().to_string();
            Model { id: id.to_string(), said, now: id == active, sees, thinks: is("thinks") }
        };
        let short: Vec<&str> = words("short").into_iter().filter(|id| names.contains(id)).collect();
        let rest = names.iter().copied().filter(|id| !short.contains(id));
        let all: Vec<Model> = short.iter().copied().chain(rest).map(model).collect();
        let efforts: Vec<String> = words("efforts").into_iter().map(str::to_string).collect();
        let at = efforts.iter().position(|e| e.eq_ignore_ascii_case(effort));
        let first = if short.is_empty() || all.len() < short.len() + FOLD { all.len() } else { short.len() };
        Models { all, first, open: false, efforts, was: at, effort: at }
    }

    /// The same list as it is now, leaving what was done to it.
    pub fn renew(&mut self, new: Models) {
        let (open, moved) = (self.open, (self.effort != self.was).then_some(self.effort));
        *self = Models { open, effort: moved.unwrap_or(new.effort), ..new };
    }

    /// Whether this one is there before the rest is asked for.
    pub fn leads(&self, id: &str) -> bool {
        self.open || self.all.iter().take(self.first).any(|m| m.id == id)
    }

    /// Whether some of them are behind a row of their own.
    pub fn folded(&self) -> bool {
        !self.open && self.first < self.all.len()
    }

    pub fn unfold(&mut self) {
        self.open = true;
    }

    /// Whether the effort can be set here.
    pub fn tunes(&self) -> bool {
        !self.efforts.is_empty()
    }

    /// The level that goes with the model, or what nobody chose is called.
    pub fn level(&self) -> &str {
        self.effort.map_or("automatic", |at| &self.efforts[at])
    }

    pub fn slide(&mut self, by: isize) {
        if self.tunes() {
            let last = self.efforts.len() as isize - 1;
            // From no level at all either way is the middle.
            self.effort = Some(self.effort.map_or(last / 2, |at| (at as isize + by).clamp(0, last)) as usize);
        }
    }

    /// Whether effort does nothing on this one.
    pub fn level_is_lost(&self, id: &str) -> bool {
        self.all.iter().any(|m| m.id == id && m.thinks == Some(false))
    }

    /// The level to set with this model, when it was changed.
    pub fn new_level(&self, id: &str) -> Option<&str> {
        (self.effort != self.was && !self.level_is_lost(id)).then(|| self.level())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reply(names: &[&str]) -> Value {
        json!({ "models": names, "active": "b", "default": "d", "short": ["b", "d"], "blind": ["d"],
                "efforts": ["off", "low", "medium", "high", "max"],
                "info": { "b": { "window": 1_048_576, "sees": true, "tools": true, "thinks": true },
                          "d": { "window": 65_536, "sees": false, "tools": false, "thinks": false } } })
    }

    #[test]
    fn each_says_what_is_known_about_it() {
        let models = Models::of(&reply(&["a", "b", "c", "d", "e"]), "high");
        let said: Vec<(&str, &str)> = models.all.iter().map(|m| (m.id.as_str(), m.said.as_str())).collect();
        assert_eq!(said[..3], [("b", "  1m context  sees images"), ("d", " 66k context  text only  no tools  your default"), ("a", "")]);
        assert!(models.all[0].now);
        // A worker from before any of this.
        let old = Models::of(&json!({ "models": ["a", "b"], "active": "b", "blind": ["a"] }), "high");
        assert_eq!((old.all[0].said.as_str(), old.folded(), old.tunes()), ("text only", false, false));
    }

    #[test]
    fn the_rest_wait_behind_a_row_when_there_are_enough() {
        let mut models = Models::of(&reply(&["a", "b", "c", "d", "e"]), "high");
        assert!(models.folded() && models.leads("d") && !models.leads("a"));
        assert!(!Models::of(&reply(&["a", "b", "c", "d"]), "high").folded());
        models.unfold();
        models.slide(1);
        models.renew(Models::of(&reply(&["a", "b", "c", "d", "e", "f"]), "high"));
        assert!(!models.folded() && models.leads("f"), "it folded up under the reader");
        assert_eq!(models.level(), "max", "the level went back by itself");
    }

    #[test]
    fn the_effort_goes_with_the_model_only_when_it_was_changed() {
        let mut models = Models::of(&reply(&["b", "d"]), "high");
        assert_eq!(models.new_level("b"), None);
        models.slide(5);
        assert_eq!((models.new_level("b"), models.new_level("d")), (Some("max"), None));
        models.slide(-1);
        assert_eq!(models.new_level("b"), None);
        let mut unset = Models::of(&reply(&["b"]), "");
        assert_eq!(unset.level(), "automatic");
        unset.slide(-1);
        assert_eq!(unset.new_level("b"), Some("medium"));
    }
}
