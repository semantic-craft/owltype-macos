//! Template exposure, argument validation and preview rendering for Agent calls.
#[cfg(test)]
use super::protocol::TemplateDetail;
use super::protocol::{
    Diagnostic, ErrorCode, ErrorData, ErrorObject, Parameter, Render, Requirement, Severity,
    Template, TemplateSummary,
};
use crate::template::library::Entry;
use crate::template::parser::{self, Diagnostic as EngineDiagnostic, Parsed, TemporalFact};
use owl_agent_contract::Method;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

fn exposed(
    entries: Value,
    matches: impl Fn(&Entry) -> bool,
) -> Result<impl Iterator<Item = (Entry, Parsed)>, String> {
    let entries: Vec<Entry> = serde_json::from_value(entries).map_err(|e| e.to_string())?;
    Ok(entries.into_iter().filter_map(move |entry| {
        if entry.exposed_to_agents != Some(true) || entry.review_state.is_some() || !matches(&entry)
        {
            return None;
        }
        let parsed = entry.parsed(false);
        if parsed.diagnostics.iter().any(|d| d.severity == "error") {
            return None;
        }
        Some((entry, parsed))
    }))
}

pub(super) fn summaries(
    entries: Value,
    matches: impl Fn(&Entry) -> bool,
) -> Result<Vec<TemplateSummary>, String> {
    Ok(exposed(entries, matches)?
        .map(|(entry, parsed)| TemplateSummary {
            id: entry.id,
            title: entry.title,
            parameters: parse_entry_parameters(&parsed),
            requirements: parse_entry_requirements(&parsed),
        })
        .collect())
}

pub(super) fn execute(mut args: Value) -> Result<Value, String> {
    let entries = args["entries"].take();
    let action = args["action"].as_str().ok_or("missing_action")?;
    if action == "count" {
        return Ok(json!(exposed(entries, |_| true)?.count()));
    }
    let method = Method::parse(action).ok_or("invalid_action")?;
    if method == Method::TemplatesList {
        return Ok(json!(summaries(entries, |_| true)?));
    }
    let id = args["id"].as_str().ok_or("missing_id")?;
    let Some((entry, parsed)) = exposed(entries, |entry| entry.id.eq_ignore_ascii_case(id))?.next()
    else {
        return Ok(json!({"error": ErrorObject {
            code: ErrorCode::TemplateNotFound, message: "Template not found".into(), data: None,
        }}));
    };
    match method {
        Method::TemplateGet => {
            let template = Template {
                id: entry.id,
                title: entry.title,
                body: entry.body,
                parameters: parse_entry_parameters(&parsed),
                requirements: parse_entry_requirements(&parsed),
            };
            Ok(json!({"result": owl_agent_contract::TemplateDetail { template }}))
        }
        Method::TemplateRender => {
            // Only native date formatting needs a second pass, and only for the selected entry.
            if parsed.context_requirements.contains("temporal") && args.get("temporal").is_none() {
                return Ok(json!({"needsTemporal": parsed}));
            }
            let arguments =
                serde_json::from_value(args["arguments"].take()).map_err(|e| e.to_string())?;
            let temporal =
                serde_json::from_value(args["temporal"].take()).map_err(|e| e.to_string())?;
            Ok(match render_template(&parsed, arguments, temporal) {
                Ok(render) => json!({"result":render}),
                Err(error) => json!({"error":error}),
            })
        }
        _ => Err("invalid_action".into()),
    }
}

fn parse_entry_requirements(parsed: &Parsed) -> Vec<Requirement> {
    let mut requirements = Vec::new();
    if parsed.context_requirements.contains("clipboard") {
        requirements.push(Requirement::Clipboard);
    }
    if parsed.context_requirements.contains("temporal") {
        requirements.push(Requirement::Date);
    }
    requirements
}

fn parse_entry_parameters(parsed: &Parsed) -> Vec<Parameter> {
    parsed
        .parameters
        .iter()
        .map(|p| Parameter {
            key: p.key.clone(),
            name: p.name.clone(),
            is_required: p.is_required,
            default_value: p.default_value.clone(),
            options: p.options.clone(),
        })
        .collect()
}

fn render_template(
    parsed: &Parsed,
    arguments: BTreeMap<String, String>,
    temporal: Option<BTreeMap<String, TemporalFact>>,
) -> Result<Render, ErrorObject> {
    let known_keys: BTreeSet<&str> = parsed.parameters.iter().map(|p| p.key.as_str()).collect();
    if let Some(key) = arguments.keys().find(|k| !known_keys.contains(k.as_str())) {
        return Err(ErrorObject {
            code: ErrorCode::InvalidParams,
            message: format!("Unknown template argument {key}"),
            data: Some(ErrorData {
                field: Some("arguments".into()),
                ..Default::default()
            }),
        });
    }
    let mut values = parsed.initial_values.clone();
    values.extend(arguments);
    let evaluation = parser::render(
        parsed,
        &values,
        "",
        None,
        true,
        &temporal.unwrap_or_default(),
    );

    let mut diagnostics: Vec<Diagnostic> = evaluation
        .diagnostics
        .into_iter()
        .map(|d: EngineDiagnostic| Diagnostic {
            severity: if d.severity == "error" {
                Severity::Error
            } else {
                Severity::Warning
            },
            message: d.message,
        })
        .collect();

    if parsed.context_requirements.contains("clipboard") {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            message: "剪贴板内容不会提供给 Agent，预览中留空。".to_string(),
        });
    }

    Ok(Render {
        preview_text: evaluation.preview_text,
        cursor_offset: evaluation.cursor_offset.map(|o| o as u32),
        missing_keys: evaluation.missing_keys,
        diagnostics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::rule;
    use crate::template::library::{BodyType, Review};

    #[test]
    fn batch_exposure_applies_to_every_template_operation() {
        let mut ready = Entry::new(
            "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".into(),
            "Meeting".into(),
            "{argument name=name}{clipboard}{cursor}".into(),
        );
        ready.body_type = BodyType::Template;
        ready.exposed_to_agents = Some(true);
        let mut hidden = ready.clone();
        hidden.id = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".into();
        hidden.exposed_to_agents = None;
        let mut broken = ready.clone();
        broken.id = "cccccccc-cccc-cccc-cccc-cccccccccccc".into();
        broken.body = "{argument name=}".into();
        let mut pending = ready.clone();
        pending.id = "dddddddd-dddd-dddd-dddd-dddddddddddd".into();
        pending.review_state = Some(Review::Pending);
        let entries = json!([hidden, pending, broken, ready]);
        let execute = |action: &str, id: &str, arguments: Value| {
            rule(
                "templates",
                json!({"action":action, "entries":entries, "id":id,"arguments":arguments}),
            )
            .unwrap()
        };
        assert_eq!(execute("count", "", json!({})), 1);
        let list = execute("templates_list", "", json!({}));
        let summaries = &list;
        assert_eq!(summaries.as_array().unwrap().len(), 1);
        assert!(summaries[0].get("body").is_none());
        assert_eq!(summaries[0]["requirements"], json!(["clipboard"]));
        let query = rule(
            "query_execute",
            json!({"domain":"templates","entries":entries,"query":"MEET"}),
        )
        .unwrap();
        assert_eq!(query["templates"], *summaries);
        for id in [&hidden.id, &pending.id, &broken.id, "invalid"] {
            for action in ["template_get", "template_render"] {
                let error: ErrorObject =
                    serde_json::from_value(execute(action, id, json!({}))["error"].clone())
                        .unwrap();
                assert_eq!(error.code, ErrorCode::TemplateNotFound);
            }
        }
        let detail: TemplateDetail =
            serde_json::from_value(execute("template_get", &ready.id, json!({}))["result"].clone())
                .unwrap();
        assert_eq!(detail.template.body, ready.body);
        assert_eq!(detail.template.parameters[0].key, "n:name");
        let render = |args| execute("template_render", &ready.id, args);
        let preview = render(json!({"n:name":"🦉"}));
        assert_eq!(preview["result"]["previewText"], "🦉");
        assert_eq!(preview["result"]["cursorOffset"], 2);
        assert_eq!(preview["result"]["diagnostics"][0]["severity"], "warning");
        assert_eq!(
            render(json!({}))["result"]["missingKeys"],
            json!(["n:name"])
        );
        assert_eq!(
            render(json!({"typo":"x"}))["error"]["data"]["field"],
            "arguments"
        );
    }
}
