//! What an agent offers in a session: models, options such as the effort, and modes. Newer agents give all of them as
//! options, older ones have lists of their own for models and modes.

use super::runs::text;
use serde_json::{Value, json};

/// The model that leaves the choice to the agent.
pub const USUAL: &str = "default";

/// What a turn wants of the session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wish {
    pub model: String,
    /// Values by the category or id of an option.
    pub options: Vec<(String, String)>,
    pub mode: &'static str,
}

impl Wish {
    pub fn read(choice: &Value, mode: &'static str) -> Self {
        let options = choice["options"].as_array().into_iter().flatten();
        let options = options.filter_map(|one| {
            let value = one["value"].as_str()?;
            Some((text(one, "id").to_owned(), value.to_owned()))
        });
        Wish {
            model: text(choice, "model").to_owned(),
            options: options.collect(),
            mode,
        }
    }
}

/// One option of a session.
#[derive(Debug, Default)]
struct Choice {
    id: String,
    category: String,
    name: String,
    now: String,
    /// Value and name.
    all: Vec<(String, String)>,
}

impl Choice {
    fn read(option: &Value) -> Option<Self> {
        if option["type"].as_str().is_some_and(|kind| kind != "select") {
            return None;
        }
        let entries = option["options"].as_array()?.iter();
        // Options can stand in groups.
        let flat = entries.flat_map(|entry| match entry["options"].as_array() {
            Some(group) => group.iter().collect(),
            None => vec![entry],
        });
        let all: Vec<_> = flat
            .filter_map(|entry| {
                let value = entry["value"].as_str()?;
                Some((
                    value.to_owned(),
                    entry["name"].as_str().unwrap_or(value).to_owned(),
                ))
            })
            .collect();
        (!all.is_empty()).then(|| Choice {
            id: text(option, "id").to_owned(),
            category: text(option, "category").to_owned(),
            name: text(option, "name").to_owned(),
            now: text(option, "currentValue").to_owned(),
            all,
        })
    }

    fn has(&self, value: &str) -> bool {
        self.all.iter().any(|(one, _)| one == value)
    }

    fn is(&self, what: &str) -> bool {
        self.category == what || (self.category.is_empty() && self.id == what)
    }

    /// The effort has one name everywhere in this app.
    fn shown_id(&self) -> &str {
        if self.is("thought_level") {
            "effort"
        } else {
            &self.id
        }
    }
}

#[derive(Debug, Default)]
pub struct Offer {
    google: bool,
    choices: Vec<Choice>,
    /// The older lists: what is set now, and all.
    models: Choice,
    modes: Choice,
}

/// A request with its parameters, and whether the turn fails without it.
type Step = (&'static str, Value, bool);

impl Offer {
    pub fn read(google: bool, session: &Value) -> Self {
        let list = |of: &Value, all: &str, now: &str, id: &str| {
            let entries = of[all].as_array().into_iter().flatten();
            let all = entries.filter_map(|one| {
                let value = one[id].as_str()?;
                Some((
                    value.to_owned(),
                    one["name"].as_str().unwrap_or(value).to_owned(),
                ))
            });
            Choice {
                now: text(of, now).to_owned(),
                all: all.collect(),
                ..Choice::default()
            }
        };
        let options = session["configOptions"].as_array().into_iter().flatten();
        Offer {
            google,
            choices: options.filter_map(Choice::read).collect(),
            models: list(
                &session["models"],
                "availableModels",
                "currentModelId",
                "modelId",
            ),
            modes: list(&session["modes"], "availableModes", "currentModeId", "id"),
        }
    }

    fn choice(&self, what: &str) -> Option<&Choice> {
        self.choices.iter().find(|choice| choice.is(what))
    }

    fn modes(&self) -> &Choice {
        self.choice("mode").unwrap_or(&self.modes)
    }

    /// The mode of the agent for one of this app. Without a fitting one it stays as it began.
    fn mode(&self, wanted: &str) -> Option<&str> {
        let modes = self.modes();
        let named = |word: &str| {
            let word = word.to_owned();
            let says = move |text: &str| {
                let text = text.to_ascii_lowercase();
                text.split(|letter: char| !letter.is_ascii_alphanumeric())
                    .any(|part| part == word)
            };
            let found = modes.all.iter().find(|(id, name)| says(id) || says(name));
            found.map(|(id, _)| id.as_str())
        };
        match wanted {
            "plan" => named("plan").or_else(|| named("architect")),
            "auto" => modes.has("auto").then_some("auto"),
            _ => None,
        }
        .or_else(|| modes.has(&modes.now).then_some(&*modes.now))
    }

    /// Whether the agent can keep to a plan by itself.
    pub fn plans(&self) -> bool {
        self.google || self.mode("plan") != self.mode("default")
    }

    /// What to ask so that a session is as wished, when it was made for `now` before.
    pub fn steps(&self, now: Option<&Wish>, wish: &Wish) -> Vec<Step> {
        let mut steps: Vec<Step> = Vec::new();
        let set = |choice: &Choice, value: &str| json!({ "configId": choice.id, "value": value });
        let new_model = now.is_none_or(|now| now.model != wish.model);
        if self.google {
            if new_model {
                let model = json!({ "modelId": wish.model });
                steps.push(("session/set_model", model, true));
            }
            let mode = now.map_or("default", |now| now.mode);
            if mode != wish.mode {
                // Sessions without native Auto reject `auto`; they stay in `default` and ask.
                let must = wish.mode != "auto";
                steps.push(("session/set_mode", json!({ "modeId": wish.mode }), must));
            }
            return steps;
        }
        if new_model {
            let (choice, method) = match self.choice("model") {
                Some(choice) => (choice, "session/set_config_option"),
                None => (&self.models, "session/set_model"),
            };
            let usual = wish.model == USUAL || !choice.has(&wish.model);
            let model = if usual { &choice.now } else { &wish.model };
            if choice.has(model) && (now.is_some() || *model != choice.now) {
                let params = if method == "session/set_model" {
                    json!({ "modelId": model })
                } else {
                    set(choice, model)
                };
                steps.push((method, params, true));
            }
        }
        for (id, value) in &wish.options {
            let before = now.and_then(|now| now.options.iter().find(|(one, _)| one == id));
            let choice = self.choices.iter().find(|choice| choice.shown_id() == id);
            let Some(choice) = choice.filter(|choice| choice.has(value)) else {
                continue;
            };
            let is_so = match before {
                Some((_, before)) => before == value && !new_model,
                None => now.is_none() && !new_model && choice.now == *value,
            };
            if !is_so {
                // Which efforts there are can depend on the model.
                steps.push(("session/set_config_option", set(choice, value), false));
            }
        }
        let had = match now {
            Some(now) => self.mode(now.mode),
            None => Some(&*self.modes().now),
        };
        if let Some(mode) = self.mode(wish.mode).filter(|mode| had != Some(mode)) {
            steps.push(match self.choice("mode") {
                Some(choice) => ("session/set_config_option", set(choice, mode), true),
                None => ("session/set_mode", json!({ "modeId": mode }), true),
            });
        }
        steps
    }

    /// The models for the list of this app.
    pub fn listed(&self) -> Vec<Value> {
        let choice = self.choice("model").unwrap_or(&self.models);
        let kinds = ["mode", "model"];
        let others = self
            .choices
            .iter()
            .filter(|one| !kinds.iter().any(|kind| one.is(kind)));
        let options: Vec<Value> = others
            .map(|one| {
                let all: Vec<Value> = one
                    .all
                    .iter()
                    .map(|(value, name)| {
                        let mut shown = json!({ "id": value, "label": name });
                        if *value == one.now {
                            shown["isDefault"] = json!(true);
                        }
                        shown
                    })
                    .collect();
                json!({
                    "id": one.shown_id(), "label": one.name, "type": "select",
                    "options": all, "currentValue": one.now,
                })
            })
            .collect();
        let can = if options.is_empty() {
            Value::Null
        } else {
            json!({ "optionDescriptors": options })
        };
        let entry = |slug: &str, name: &str, usual: bool| {
            let mut entry = json!({ "slug": slug, "name": name, "capabilities": can });
            if usual {
                entry["isDefault"] = json!(true);
            }
            entry
        };
        if choice.all.is_empty() {
            return vec![entry(USUAL, "Default", true)];
        }
        let all = choice.all.iter();
        all.map(|(slug, name)| entry(slug, name, *slug == choice.now))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wish(model: &str, effort: &str, mode: &'static str) -> Wish {
        let options = json!([{ "id": "effort", "value": effort }]);
        Wish::read(&json!({ "model": model, "options": options }), mode)
    }

    #[test]
    fn sets_only_what_differs_with_options() {
        let offer = Offer::read(
            false,
            &json!({ "configOptions": [
                { "id": "m", "category": "mode", "type": "select", "name": "Mode", "currentValue": "agent",
                  "options": [{ "value": "agent", "name": "Agent" }, { "value": "x-plan", "name": "Plan" }] },
                { "id": "model", "category": "model", "type": "select", "name": "Model", "currentValue": "a",
                  "options": [{ "group": "g", "name": "G", "options": [
                      { "value": "a", "name": "A" }, { "value": "b", "name": "B" }] }] },
                { "id": "think", "category": "thought_level", "type": "select", "name": "Effort", "currentValue": "low",
                  "options": [{ "value": "low", "name": "Low" }, { "value": "high", "name": "High" }] },
                { "id": "loud", "type": "boolean", "name": "Loud", "currentValue": false },
            ] }),
        );
        let listed = offer.listed();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0]["isDefault"], true);
        let shown = &listed[1]["capabilities"]["optionDescriptors"];
        assert_eq!(
            (shown[0]["id"].as_str(), shown[1].is_null()),
            (Some("effort"), true)
        );
        assert!(offer.plans());

        assert!(
            offer
                .steps(None, &wish("gone", "none", "default"))
                .is_empty()
        );
        let first = wish("b", "high", "plan");
        let steps = offer.steps(None, &first);
        let sent: Vec<_> = steps
            .iter()
            .map(|(_, it, _)| (text(it, "configId"), text(it, "value")))
            .collect();
        assert_eq!(sent, [("model", "b"), ("think", "high"), ("m", "x-plan")]);
        assert!(offer.steps(Some(&first), &first).is_empty());
        let back = offer.steps(Some(&first), &wish("b", "high", "default"));
        assert_eq!(back[0].1["value"], "agent");
    }

    #[test]
    fn understands_the_older_lists_and_none_at_all() {
        let old = Offer::read(
            false,
            &json!({
                "models": { "currentModelId": "a", "availableModels": [{ "modelId": "a" }, { "modelId": "b", "name": "B" }] },
                "modes": { "currentModeId": "code", "availableModes": [{ "id": "code", "name": "Code" }] },
            }),
        );
        let steps = old.steps(None, &wish("b", "high", "plan"));
        assert_eq!(
            steps,
            [("session/set_model", json!({ "modelId": "b" }), true)]
        );
        assert!(!old.plans());
        let none = Offer::read(false, &json!({ "sessionId": "s" }));
        assert_eq!(none.listed()[0]["slug"], USUAL);
        assert!(none.steps(None, &wish(USUAL, "", "auto")).is_empty());
    }

    #[test]
    fn google_keeps_its_own_way() {
        let google = Offer::read(true, &json!({}));
        let steps = google.steps(None, &wish("gemini-x-high", "", "auto"));
        let sent: Vec<_> = steps
            .iter()
            .map(|(method, _, must)| (*method, *must))
            .collect();
        assert_eq!(
            sent,
            [("session/set_model", true), ("session/set_mode", false)]
        );
    }
}
