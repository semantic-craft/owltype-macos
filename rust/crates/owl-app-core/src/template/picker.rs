//! Cache search text and matching row indices. Navigation only moves the cursor.
use super::library::{self, Category, Entry};
use crate::foundation_text::{case_contains, localized_contains, trim_spaces};
use crate::storage::host::{decode, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: String,
    display: String,
    search_text: String,
}

#[derive(Default)]
pub struct Picker {
    entries: Vec<Entry>,
    rows: Vec<Row>,
    query: String,
    tag: Option<String>,
    prompt: bool,
    visible: Vec<usize>,
    selection: i64,
}

impl Picker {
    pub(super) fn new(args: Value) -> Result<Self> {
        let mut picker = Self::default();
        if let Some(entries) = args.get("entries") {
            picker.entries = library::sorted(&decode::<Vec<Entry>>(entries.clone())?);
            picker.rows = picker
                .entries
                .iter()
                .map(|entry| Row {
                    id: entry.id.clone(),
                    display: entry.title.clone(),
                    search_text: library::search_text(entry),
                })
                .collect();
        } else {
            picker.rows = decode(args["rows"].clone())?;
        }
        picker.query = args["query"].as_str().unwrap_or_default().into();
        picker.prompt = args["promptOnly"] == true;
        picker.filter();
        Ok(picker)
    }

    fn filter(&mut self) {
        let query = trim_spaces(&self.query);
        self.visible = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                if let Some(entry) = self.entries.get(index) {
                    if (self.prompt && entry.category != Category::Prompt)
                        || self
                            .tag
                            .as_ref()
                            .is_some_and(|tag| !case_contains(&entry.tags, tag))
                    {
                        return None;
                    }
                }
                (query.is_empty() || localized_contains(&row.search_text, query)).then_some(index)
            })
            .collect();
        self.clamp();
    }

    fn clamp(&mut self) {
        self.selection = self.selection.max(0).min(self.visible.len() as i64 - 1);
    }

    pub(super) fn event(&mut self, event: &str, args: Value) -> Result<Value> {
        match event {
            "snapshot" => {}
            "query" => {
                self.query = decode(args["query"].clone())?;
                self.filter();
            }
            "scope" => {
                let old = self.visible.get(self.selection as usize).copied();
                self.tag = decode(args["tag"].clone())?;
                self.prompt = args["promptOnly"] == true;
                self.selection = 0;
                self.filter();
                if let Some(position) = self.visible.iter().position(|i| Some(*i) == old) {
                    self.selection = position as i64;
                }
            }
            "select" => {
                let index: i64 = decode(args["index"].clone())?;
                if self.visible.get(index as usize).is_some() {
                    self.selection = index;
                }
            }
            "move" => {
                self.selection = self
                    .selection
                    .saturating_add(decode(args["delta"].clone())?);
                self.clamp();
            }
            "number" => {
                let number = args["number"].as_u64().unwrap_or_default();
                return Ok(
                    json!({"index":(1..=9).contains(&number).then(|| self.visible.get(number as usize-1)).flatten()}),
                );
            }
            _ => return Err("invalid_event".into()),
        }
        let issue = self
            .visible
            .get(self.selection as usize)
            .and_then(|i| self.entries.get(*i))
            .and_then(|entry| {
                if entry.body.len() > super::MAX_BODY_BYTES {
                    Some("模板数据超出处理范围或无法读取，请缩短内容后重试。".into())
                } else {
                    entry.execution_issue()
                }
            });
        let mut view = json!({"selection":self.selection,"query":self.query,"issue":issue});
        if matches!(event, "snapshot" | "query" | "scope") {
            view["visible"] = json!(self.visible);
        }
        if event == "snapshot" {
            view["rows"] = json!(self.rows);
            view["tags"] = json!(library::tags(&self.entries));
        }
        Ok(view)
    }
}
