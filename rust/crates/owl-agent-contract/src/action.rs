use crate::common::deserialize_some;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

const KEYBOARD_CATALOG_JSON: &str = include_str!("../../owl-app-core/assets/keyboard_catalog.json");
const INPUT_METHODS: [&str; 3] = ["pinyin", "doublePinyin", "wubi"];
const DOUBLE_PINYIN_SCHEMES: [&str; 8] = [
    "flypy", "mspy", "shoudao", "ziranma", "sogou", "abc", "ziguang", "jiajia",
];
const WUBI_SCHEMES: [&str; 4] = ["jidian86", "pinyinMix", "jidian98", "pinyinMix98"];
const WUBI_CANDIDATE_MODES: [&str; 3] = ["normal", "singleFirst", "singleOnly"];

static BOOL_KEYBOARD_OPTION_KEYS: LazyLock<BTreeSet<String>> = LazyLock::new(boolean_option_keys);

fn boolean_option_keys() -> BTreeSet<String> {
    let catalog: Value = serde_json::from_str(KEYBOARD_CATALOG_JSON)
        .expect("embedded keyboard_catalog.json is valid JSON");
    let mut keys = BTreeSet::new();
    if let Some(switches) = catalog.get("switches").and_then(Value::as_array) {
        for row in switches {
            if let Some(id) = row.get("id").and_then(Value::as_str) {
                keys.insert(id.to_owned());
            }
        }
    }
    if let Some(fuzzy) = catalog.get("fuzzy").and_then(Value::as_array) {
        for row in fuzzy {
            if let Some(id) = row.get("id").and_then(Value::as_str) {
                keys.insert(format!("fuzzy.{id}"));
            }
        }
    }
    keys.insert("keyboardRerankEnabled".to_owned());
    keys.insert("settledRerankEnabled".to_owned());
    keys.insert("rememberAppMode".to_owned());
    keys
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActAction {
    SetInputMode,
    SetKeyboardOption,
    SetAppEnglish,
    PinWord,
    UnpinWord,
    RedeployEngine,
}

impl ActAction {
    pub const ALL: [ActAction; 6] = [
        ActAction::SetInputMode,
        ActAction::SetKeyboardOption,
        ActAction::SetAppEnglish,
        ActAction::PinWord,
        ActAction::UnpinWord,
        ActAction::RedeployEngine,
    ];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActParams {
    pub action: ActAction,
    #[serde(
        default,
        deserialize_with = "deserialize_some",
        skip_serializing_if = "Option::is_none"
    )]
    pub params: Option<BTreeMap<String, Value>>,
}

fn string_field<'a>(
    map: &'a BTreeMap<String, Value>,
    name: &'static str,
) -> Result<&'a str, &'static str> {
    map.get(name).and_then(Value::as_str).ok_or(name)
}

impl ActParams {
    pub fn validate(&self) -> Result<(), &'static str> {
        match self.action {
            ActAction::SetInputMode => {
                let params = self.fields(&["mode"])?;
                match params.get("mode").and_then(Value::as_str) {
                    Some("chinese" | "english") => Ok(()),
                    _ => Err("mode"),
                }
            }
            ActAction::SetKeyboardOption => self.validate_keyboard_option(),
            ActAction::SetAppEnglish => self.validate_app_english(),
            ActAction::PinWord | ActAction::UnpinWord => self.validate_pin(),
            ActAction::RedeployEngine => match &self.params {
                None => Ok(()),
                Some(map) if map.is_empty() => Ok(()),
                Some(_) => Err("params"),
            },
        }
    }

    fn fields(&self, allowed: &[&str]) -> Result<&BTreeMap<String, Value>, &'static str> {
        let map = self.params.as_ref().ok_or("params")?;
        if map.keys().all(|key| allowed.contains(&key.as_str())) {
            Ok(map)
        } else {
            Err("params")
        }
    }

    fn validate_keyboard_option(&self) -> Result<(), &'static str> {
        let map = self.fields(&["key", "value"])?;
        let key = string_field(map, "key")?;
        let value = map.get("value").ok_or("value")?;
        let one_of = |choices: &[&str]| value.as_str().is_some_and(|v| choices.contains(&v));
        let valid = match key {
            "inputMethod" => one_of(&INPUT_METHODS),
            "doublePinyinScheme" => one_of(&DOUBLE_PINYIN_SCHEMES),
            "wubiScheme" => one_of(&WUBI_SCHEMES),
            "wubiCandidateMode" => one_of(&WUBI_CANDIDATE_MODES),
            "pageSize" => value.as_i64().is_some_and(|n| (3..=9).contains(&n)),
            other if BOOL_KEYBOARD_OPTION_KEYS.contains(other) => value.is_boolean(),
            _ => return Err("key"),
        };
        valid.then_some(()).ok_or("value")
    }

    fn validate_app_english(&self) -> Result<(), &'static str> {
        let map = self.fields(&["bundleId", "enabled"])?;
        let bundle = string_field(map, "bundleId")?;
        let bundle_ok = (1..=128).contains(&bundle.len())
            && bundle
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
        if !bundle_ok {
            return Err("bundleId");
        }
        if map.get("enabled").is_some_and(Value::is_boolean) {
            Ok(())
        } else {
            Err("enabled")
        }
    }

    fn validate_pin(&self) -> Result<(), &'static str> {
        let map = self.fields(&["code", "text", "traditional"])?;
        let code = string_field(map, "code")?;
        let code_ok =
            (1..=64).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase());
        if !code_ok {
            return Err("code");
        }
        let text = string_field(map, "text")?;
        let text_ok = (1..=64).contains(&text.chars().count())
            && !text.trim().is_empty()
            && text.chars().all(|c| !c.is_control());
        if !text_ok {
            return Err("text");
        }
        if map.get("traditional").is_some_and(|v| !v.is_boolean()) {
            return Err("traditional");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActResult {
    pub action: ActAction,
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}
