//! The list of models to choose from: what is known of each, in which group it goes, and
//! the effort, which is set in the same place.

use serde_json::Value;

use crate::steps::amount;

/// What is said of a model nobody has described.
pub const UNKNOWN: &str = "No data found";

/// A model's name as it is read: `kimi-k3.2-flash` is `kimi k3.2 flash`, and `claude-opus-5-6` is
/// `claude opus 5.6`. Only ever for the screen. Everything that is sent has the id itself.
pub fn readable(id: &str) -> String {
    let digits = |part: &str| (1..=2).contains(&part.len()) && part.chars().all(|c| c.is_ascii_digit());
    let mut out = String::with_capacity(id.len());
    let mut last = "";
    for part in id.split(['-', '_', ':']).filter(|part| !part.is_empty()) {
        // The number a part ends with, which can have a letter before it: `v3-2`.
        let number = &last[last.trim_end_matches(|c: char| c.is_ascii_digit()).len()..];
        if !last.is_empty() {
            out.push(if digits(number) && digits(part) && !last.contains('.') { '.' } else { ' ' });
        }
        out.push_str(part);
        last = part;
    }
    out
}

/// Something a model can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Can {
    Reason,
    Tools,
    See,
}

impl Can {
    pub fn word(self) -> &'static str {
        match self {
            Can::Reason => "Reasoning",
            Can::Tools => "Tools",
            Can::See => "Vision",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub id: String,
    /// Where it is listed: `Recent`, `Recommended` or `Other models`.
    pub group: &'static str,
    /// `  1m context`, in one width for the whole list, or blank.
    pub context: String,
    /// What it can do, or `None` when nobody says.
    pub can: Option<Vec<Can>>,
    pub now: bool,
    /// The one all chats are on, while this chat is on another.
    pub default: bool,
    /// Known to take no pictures.
    pub blind: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Models {
    /// In the order they are listed, one group after the other.
    pub all: Vec<Model>,
    /// Whether the worker is still asking about them, so that what is not known may be soon.
    pub looking: bool,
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
        let model = |id: &str, group: &'static str| {
            let abilities = [(Can::Reason, "thinks"), (Can::Tools, "tools"), (Can::See, "sees")];
            let known: Vec<(Can, bool)> = abilities.iter().filter_map(|(can, key)| Some((*can, info(id, key)?.as_bool()?))).collect();
            let context = window(id).map_or(String::new(), |n| format!("{:>4} context", amount(n)));
            Model {
                id: id.to_string(),
                group,
                context: if sized { format!("{context:<12}") } else { context },
                blind: blind.contains(&id) || known.contains(&(Can::See, false)),
                // One that is only known to be blind is as good as undescribed.
                can: known.iter().any(|(can, is)| *is || *can != Can::See).then(|| known.iter().filter(|(_, is)| *is).map(|(can, _)| *can).collect()),
                now: id == active,
                default: id == default && id != active,
            }
        };
        let (recent, best) = (words("recent"), words("recommended"));
        let mut all: Vec<Model> = Vec::new();
        for (group, ids) in [("Recent", &recent), ("Recommended", &best), ("Other models", &names)] {
            for id in ids {
                if names.contains(id) && !all.iter().any(|m| m.id == *id) {
                    all.push(model(id, group));
                }
            }
        }
        let efforts: Vec<String> = words("efforts").into_iter().map(str::to_string).collect();
        let at = efforts.iter().position(|e| e.eq_ignore_ascii_case(effort));
        let looking = data.get("more").and_then(Value::as_bool) == Some(true);
        Models { all, looking, efforts, was: at, effort: at }
    }

    /// The same list as it is now, with the effort left where it was moved to.
    pub fn renew(&mut self, new: Models) {
        let moved = (self.effort != self.was).then_some(self.effort);
        *self = Models { effort: moved.unwrap_or(new.effort), ..new };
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
        self.all.iter().any(|m| m.id == id && m.can.as_ref().is_some_and(|can| !can.contains(&Can::Reason)))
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
        json!({ "models": names, "active": "b", "default": "d", "recent": ["b", "d"], "recommended": ["d", "c", "gone"], "blind": ["d", "e"],
                "efforts": ["off", "low", "medium", "high", "max"],
                "info": { "b": { "window": 1_048_576, "sees": true, "tools": true, "thinks": true },
                          "d": { "window": 65_536, "sees": false, "tools": false, "thinks": false },
                          "e": { "window": 0, "sees": false, "tools": null, "thinks": null } } })
    }

    #[test]
    fn a_name_is_read_without_its_dashes() {
        for (id, said) in [
            ("kimi-k3.2-flash", "kimi k3.2 flash"),
            ("claude-opus-5-6", "claude opus 5.6"),
            ("claude-haiku-4-5-20251001", "claude haiku 4.5 20251001"),
            ("deepseek-v4.1-flash:1214", "deepseek v4.1 flash 1214"),
            ("deepseek-v3-2-exp", "deepseek v3.2 exp"),
            ("gemma4:31b", "gemma4 31b"),
            ("gpt-4-32k", "gpt 4 32k"),
            ("gpt-4-1106-preview", "gpt 4 1106 preview"),
            ("glm-5.3-2", "glm 5.3 2"),
            ("moonshotai/kimi_k3.1-pro", "moonshotai/kimi k3.1 pro"),
            ("", ""),
        ] {
            assert_eq!(readable(id), said, "{id}");
        }
    }

    #[test]
    fn each_is_listed_once_in_the_first_group_that_has_it() {
        let models = Models::of(&reply(&["a", "b", "c", "d"]), "high");
        let said: Vec<(&str, &str)> = models.all.iter().map(|m| (m.group, m.id.as_str())).collect();
        assert_eq!(said, [("Recent", "b"), ("Recent", "d"), ("Recommended", "c"), ("Other models", "a")]);
        assert_eq!(models.all.iter().map(|m| (m.now, m.default)).collect::<Vec<_>>()[..2], [(true, false), (false, true)]);
    }

    #[test]
    fn what_is_not_known_is_not_guessed() {
        let models = Models::of(&reply(&["a", "b", "d", "e"]), "high");
        let of = |id: &str| models.all.iter().find(|m| m.id == id).unwrap();
        assert_eq!((of("b").context.as_str(), of("b").can.clone()), ("  1m context", Some(vec![Can::Reason, Can::Tools, Can::See])));
        assert_eq!((of("d").can.clone(), of("d").blind), (Some(vec![]), true));
        assert_eq!((of("a").can.clone(), of("a").blind, of("a").context.trim()), (None, false, ""));
        assert_eq!((of("e").can.clone(), of("e").blind), (None, true));
        // A worker from before any of this.
        let old = Models::of(&json!({ "models": ["a", "b"], "active": "b", "blind": ["a"] }), "high");
        assert_eq!((old.all.len(), old.all[0].blind, old.tunes()), (2, true, false));
    }

    #[test]
    fn the_effort_goes_with_the_model_only_when_it_was_changed() {
        let mut models = Models::of(&reply(&["b", "d"]), "high");
        assert_eq!(models.new_level("b"), None);
        models.slide(5);
        assert_eq!((models.new_level("b"), models.new_level("d")), (Some("max"), None));
        models.renew(Models::of(&reply(&["b", "d", "e"]), "high"));
        assert_eq!((models.level(), models.all.len()), ("max", 3), "the level went back by itself");
        models.slide(-1);
        assert_eq!(models.new_level("b"), None);
        let mut unset = Models::of(&reply(&["b"]), "");
        assert_eq!(unset.level(), "automatic");
        unset.slide(-1);
        assert_eq!(unset.new_level("b"), Some("medium"));
    }
}
