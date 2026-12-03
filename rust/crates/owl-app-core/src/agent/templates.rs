//! Template exposure, argument validation and preview rendering for Agent calls.
#[cfg(test)]
use super::protocol::TemplateDetail;
use super::protocol::{
    Diagnostic, ErrorCode, ErrorData, ErrorObject, Parameter, Render, Requirement, Severity,
    Template, TemplateSummary,
};
#[cfg(test)]
use crate::template::library::{valid_id, Library, Review};
use crate::template::library::{BodyType, Entry};
use crate::template::parser::{self, Diagnostic as EngineDiagnostic, Parsed, TemporalFact};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
fn is_template_exposed(entry: &Entry) -> bool {
    entry.exposed_to_agents.unwrap_or(false)
        && entry.review_state.is_none()
        && entry.execution_issue().is_none()
}

#[cfg(test)]
fn exposed_templates(library: &Library) -> Vec<&Entry> {
    library
        .entries
        .iter()
        .filter(|e| is_template_exposed(e))
        .collect()
}

#[cfg(test)]
fn find_exposed_template<'a>(library: &'a Library, id: &str) -> Option<&'a Entry> {
    if !valid_id(id) {
        return None;
    }
    exposed_templates(library)
        .into_iter()
        .find(|e| e.id.eq_ignore_ascii_case(id))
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

#[cfg(test)]
fn template_summary(entry: &Entry) -> TemplateSummary {
    let parsed = entry.parsed(false);
    TemplateSummary {
        id: entry.id.to_uppercase(),
        title: entry.title.clone(),
        parameters: parse_entry_parameters(&parsed),
        requirements: parse_entry_requirements(&parsed),
    }
}

#[cfg(test)]
fn template_detail(entry: &Entry) -> TemplateDetail {
    let summary = template_summary(entry);
    TemplateDetail {
        template: Template {
            id: summary.id,
            title: summary.title,
            body: entry.body.clone(),
            parameters: summary.parameters,
            requirements: summary.requirements,
        },
    }
}

#[cfg(test)]
fn get_template(library: &Library, id: &str) -> Result<TemplateDetail, ErrorObject> {
    match find_exposed_template(library, id) {
        Some(entry) => Ok(template_detail(entry)),
        None => Err(ErrorObject {
            code: ErrorCode::TemplateNotFound,
            message: "Template not found".to_string(),
            data: None,
        }),
    }
}

fn render_template(
    entry: &Entry,
    arguments: Option<&BTreeMap<String, String>>,
    temporal_facts: Option<&BTreeMap<String, TemporalFact>>,
) -> Result<Render, ErrorObject> {
    let parsed = entry.parsed(false);
    let known_keys: BTreeSet<&str> = parsed.parameters.iter().map(|p| p.key.as_str()).collect();

    if let Some(args) = arguments {
        let mut unknown_keys: Vec<&str> = args
            .keys()
            .filter(|k| !known_keys.contains(k.as_str()))
            .map(|s| s.as_str())
            .collect();
        unknown_keys.sort_unstable();
        if let Some(first_unknown) = unknown_keys.first() {
            return Err(ErrorObject {
                code: ErrorCode::InvalidParams,
                message: format!("Unknown template argument {first_unknown}"),
                data: Some(ErrorData {
                    field: Some("arguments".to_string()),
                    supported_protocol_versions: None,
                }),
            });
        }
    }

    let mut values = parsed.initial_values.clone();
    if let Some(args) = arguments {
        for (k, v) in args {
            values.insert(k.clone(), v.clone());
        }
    }

    let empty_temporal = BTreeMap::new();
    let temporal = temporal_facts.unwrap_or(&empty_temporal);

    // Agent render never reads clipboard: allow_empty = true, clipboard = ""
    let evaluation = parser::render(&parsed, &values, "", None, true, temporal);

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

pub(super) fn filter_exposed(args: Value) -> Result<Value, String> {
    let entries = args["entries"]
        .as_array()
        .ok_or_else(|| "missing entries array".to_string())?;

    let mut exposed_ids = Vec::new();
    for raw in entries {
        let id = raw["id"].as_str().unwrap_or("");
        let is_exposed = raw["is_exposed"].as_bool().unwrap_or(false);
        let is_pending = raw["is_pending_review"].as_bool().unwrap_or(false);
        let has_issue = !raw["execution_issue"].is_null();

        if is_exposed && !is_pending && !has_issue {
            exposed_ids.push(id.to_string());
        }
    }
    Ok(json!(exposed_ids))
}

pub(super) fn summary(args: Value) -> Result<Value, String> {
    let id = args["id"].as_str().unwrap_or("");
    let title = args["title"].as_str().unwrap_or("");
    let body = args["body"].as_str().unwrap_or("");
    let parsed = parser::parse(body, false, false, false, vec![]);
    let summary = TemplateSummary {
        id: id.to_uppercase(),
        title: title.to_string(),
        parameters: parse_entry_parameters(&parsed),
        requirements: parse_entry_requirements(&parsed),
    };
    serde_json::to_value(&summary).map_err(|e| e.to_string())
}

pub(super) fn detail(args: Value) -> Result<Value, String> {
    let id = args["id"].as_str().unwrap_or("");
    let title = args["title"].as_str().unwrap_or("");
    let body = args["body"].as_str().unwrap_or("");
    let parsed = parser::parse(body, false, false, false, vec![]);
    let template = Template {
        id: id.to_uppercase(),
        title: title.to_string(),
        body: body.to_string(),
        parameters: parse_entry_parameters(&parsed),
        requirements: parse_entry_requirements(&parsed),
    };
    serde_json::to_value(&template).map_err(|e| e.to_string())
}

pub(super) fn render(args: Value) -> Result<Value, String> {
    let entry_val = &args["entry"];
    let id = entry_val["id"].as_str().unwrap_or("");
    let title = entry_val["title"].as_str().unwrap_or("");
    let body = entry_val["body"].as_str().unwrap_or("");

    let mut entry = Entry::new(id.to_string(), title.to_string(), body.to_string());
    entry.body_type = BodyType::Template;

    let arguments: Option<BTreeMap<String, String>> = args
        .get("arguments")
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    let temporal_facts: Option<BTreeMap<String, TemporalFact>> = args
        .get("temporal")
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    match render_template(&entry, arguments.as_ref(), temporal_facts.as_ref()) {
        Ok(render) => serde_json::to_value(&render).map_err(|e| e.to_string()),
        Err(err) => {
            if err.code == ErrorCode::InvalidParams {
                if let Some(msg) = err.message.strip_prefix("Unknown template argument ") {
                    return Err(format!("unknown_argument:{msg}"));
                }
            }
            Err(err.message)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_exposure_filtering() {
        let mut ready = Entry::new(
            "11111111-1111-1111-1111-111111111111".to_string(),
            "Ready".to_string(),
            "Body".to_string(),
        );
        ready.exposed_to_agents = Some(true);

        let mut unexposed = Entry::new(
            "22222222-2222-2222-2222-222222222222".to_string(),
            "Unexposed".to_string(),
            "Body".to_string(),
        );
        unexposed.exposed_to_agents = Some(false);

        let mut pending = Entry::new(
            "33333333-3333-3333-3333-333333333333".to_string(),
            "Pending".to_string(),
            "Body".to_string(),
        );
        pending.exposed_to_agents = Some(true);
        pending.review_state = Some(Review::Pending);

        let mut broken = Entry::new(
            "44444444-4444-4444-4444-444444444444".to_string(),
            "Broken".to_string(),
            "{argument name=}".to_string(),
        );
        broken.body_type = BodyType::Template;
        broken.exposed_to_agents = Some(true);

        assert!(is_template_exposed(&ready));
        assert!(!is_template_exposed(&unexposed));
        assert!(!is_template_exposed(&pending));
        assert!(!is_template_exposed(&broken));

        let lib = Library {
            format_version: 1,
            entries: vec![ready, unexposed, pending, broken],
        };

        let exposed = exposed_templates(&lib);
        assert_eq!(exposed.len(), 1);
        assert_eq!(exposed[0].title, "Ready");
    }

    #[test]
    fn test_find_and_get_template() {
        let mut entry = Entry::new(
            "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
            "Test".to_string(),
            "Hello {argument name=name}".to_string(),
        );
        entry.body_type = BodyType::Template;
        entry.exposed_to_agents = Some(true);

        let lib = Library {
            format_version: 1,
            entries: vec![entry],
        };

        let found = find_exposed_template(&lib, "AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA");
        assert!(found.is_some());
        assert_eq!(found.unwrap().title, "Test");

        assert!(find_exposed_template(&lib, "not-a-uuid").is_none());
        assert!(find_exposed_template(&lib, "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb").is_none());

        let detail = get_template(&lib, "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa").unwrap();
        assert_eq!(detail.template.title, "Test");
        assert_eq!(detail.template.parameters.len(), 1);
        assert_eq!(detail.template.parameters[0].name, "name");
    }

    #[test]
    fn test_render_arguments_and_missing_keys() {
        let mut entry = Entry::new(
            "11111111-1111-1111-1111-111111111111".to_string(),
            "Meeting".to_string(),
            "会议：{argument name=议题}，语气：{argument name=语气 default=正式}{cursor}"
                .to_string(),
        );
        entry.body_type = BodyType::Template;

        let mut args = BTreeMap::new();
        args.insert("n:议题".to_string(), "发版".to_string());

        let render = render_template(&entry, Some(&args), None).unwrap();
        assert_eq!(render.preview_text, "会议：发版，语气：正式");
        assert_eq!(
            render.cursor_offset,
            Some("会议：发版，语气：正式".encode_utf16().count() as u32)
        );
        assert_eq!(render.missing_keys, Vec::<String>::new());

        // Missing argument
        let missing_render = render_template(&entry, None, None).unwrap();
        assert_eq!(missing_render.missing_keys, vec!["n:议题"]);

        // Unknown argument rejection
        let mut bad_args = BTreeMap::new();
        bad_args.insert("n:主题".to_string(), "x".to_string());
        let err = render_template(&entry, Some(&bad_args), None).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidParams);
        assert_eq!(err.message, "Unknown template argument n:主题");
        assert_eq!(
            err.data.and_then(|d| d.field),
            Some("arguments".to_string())
        );
    }

    #[test]
    fn test_render_clipboard_safety() {
        let mut entry = Entry::new(
            "11111111-1111-1111-1111-111111111111".to_string(),
            "Quote".to_string(),
            "引用：{clipboard}".to_string(),
        );
        entry.body_type = BodyType::Template;

        let render = render_template(&entry, None, None).unwrap();
        assert_eq!(render.preview_text, "引用：");
        assert!(render
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Warning && d.message.contains("剪贴板")));
    }
}
