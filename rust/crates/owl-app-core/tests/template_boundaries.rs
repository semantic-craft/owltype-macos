use owl_app_core::template::parser::{parse, render, Kind};
use std::collections::BTreeMap;

#[test]
fn nested_and_unclosed_legacy_delimiters_preserve_source() {
    let body = "前{{outer{{inner}}}} 后{{unclosed";
    for legacy in [false, true] {
        let parsed = parse(body, false, legacy, false, vec![]);
        assert_eq!(
            parsed
                .tokens
                .iter()
                .map(|t| t.raw.as_str())
                .collect::<String>(),
            body
        );
        assert_eq!(parsed.parameters.len(), 1);
        assert_eq!(parsed.parameters[0].key, "n:outer{{inner");
        let last = parsed.tokens.last().unwrap();
        assert!(matches!(last.kind, Kind::Literal));
        assert!(last.raw.ends_with("{{unclosed"));
    }
}

#[test]
fn template_ranges_are_utf16_and_expansion_is_single_pass() {
    let body = "👩\u{200d}💻\u{200b}{{a}}{cursor}🤖{{b}}";
    let parsed = parse(body, false, false, false, vec![]);
    let fields: Vec<_> = parsed
        .tokens
        .iter()
        .filter(|t| matches!(t.kind, Kind::Parameter(_)))
        .map(|t| (t.range.location, t.range.length))
        .collect();
    assert_eq!(fields, [(6, 5), (21, 5)]);
    let values = BTreeMap::from([("n:a".into(), "{{b}}".into()), ("n:b".into(), "替".into())]);
    let result = render(
        &parsed,
        &values,
        "notRequested",
        None,
        false,
        &BTreeMap::new(),
    );
    assert!(result.diagnostics.is_empty());
    assert!(result.missing_keys.is_empty());
    assert_eq!(result.preview_text, "👩\u{200d}💻\u{200b}{{b}}🤖替");
    assert_eq!(result.cursor_offset, Some(11));
}

#[test]
fn large_template_keeps_the_last_field_after_many_utf8_boundaries() {
    let prefix = "界🤖\u{200b}".repeat(32_768);
    let parsed = parse(
        &format!("{prefix}{{{{last}}}}"),
        false,
        false,
        false,
        vec![],
    );
    assert_eq!(parsed.tokens.len(), 2);
    assert_eq!(parsed.tokens[0].raw, prefix);
    let field = &parsed.tokens[1];
    assert_eq!((field.range.location, field.range.length), (131_072, 8));
    assert!(matches!(&field.kind, Kind::Parameter(key) if key == "n:last"));
}
