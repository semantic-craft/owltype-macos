//! Owltype-owned business rules. Platform effects use explicit injected primitives;
//! no AppKit, IMK or credential dependencies.

pub mod agent;
pub mod ai;
pub mod client_capability;
pub mod foundation_text;
pub mod host_delivery;
pub mod keyboard;
pub mod provider;
pub mod pure_rules;
pub mod resource_catalog;
pub mod storage;
#[path = "storage/dispatch.rs"]
pub mod storage_dispatch;
pub mod template;
pub mod user_data;

use crate::template::session::Session as TemplateSession;
use serde_json::{json, Value};

/// Existing per-application initial input mode; preferences are supplied by the host.
pub fn initial_ascii_mode(
    bundle_id: &str,
    english_bundle_ids: &[String],
    default_ascii: bool,
) -> bool {
    default_ascii || english_bundle_ids.iter().any(|id| id == bundle_id)
}

/// Convert a macOS UTF-16 range to UTF-8 byte boundaries, rejecting split surrogates.
/// Empty ranges are valid only at a scalar boundary. Addition never wraps.
pub fn utf16_range(text: &str, location: usize, length: usize) -> Option<std::ops::Range<usize>> {
    let end = location.checked_add(length)?;
    let mut units = 0;
    let mut start_byte = None;
    let mut end_byte = None;
    for (byte, character) in text.char_indices() {
        if units == location {
            start_byte = Some(byte);
        }
        if units == end {
            end_byte = Some(byte);
        }
        units += character.len_utf16();
    }
    if units == location {
        start_byte = Some(text.len());
    }
    if units == end {
        end_byte = Some(text.len());
    }
    Some(start_byte?..end_byte?)
}

/// Owned session state addressed by the App ABI.
pub enum AppSession {
    Pins(crate::user_data::Pins),
    TextInserter(crate::host_delivery::Inserter),
    SelectionGesture(crate::ai::selection::Gesture),
    SelectionRewrite(crate::ai::selection::Rewrite),
    Verification(crate::ai::business::Verification),
    AskAttempts(crate::ai::business::Attempts),
    Receipt(crate::ai::verification::Receipt),
    Conversation(crate::ai::business::Conversation),
    ProviderCall { remaining: usize, cancelled: bool },
    ProviderStream(crate::provider::wire::Stream),
    Delivery(crate::host_delivery::Delivery),
    Focus(crate::host_delivery::Focus),
    Template(TemplateSession),
    AgentDelivery(crate::agent::delivery::DeliveryCoordinatorCore),
}
impl AppSession {
    pub fn create(kind: &str, args: Value) -> Result<Self, String> {
        match kind {
            "pins" => Ok(Self::Pins(crate::user_data::Pins::new(args))),
            "textInserter" => Ok(Self::TextInserter(Default::default())),
            "selectionGesture" => Ok(Self::SelectionGesture(Default::default())),
            "selectionRewrite" => Ok(Self::SelectionRewrite(crate::ai::selection::Rewrite::new(
                args,
            ))),
            "verification" => Ok(Self::Verification(crate::ai::business::Verification::new(
                args,
            ))),
            "askAttempts" => Ok(Self::AskAttempts(crate::ai::business::Attempts::new(args))),
            "verificationReceipt" => Ok(Self::Receipt(crate::ai::verification::Receipt::new(args))),
            "conversation" => Ok(Self::Conversation(crate::ai::business::Conversation::new(
                args,
            ))),
            "providerCall" => Ok(Self::ProviderCall {
                remaining: crate::provider::wire::max_attempts(
                    args["purpose"].as_str().unwrap_or(""),
                ),
                cancelled: false,
            }),
            "providerStream" => Ok(Self::ProviderStream(crate::provider::wire::Stream::new(
                args["responses"] == true,
            ))),
            "focus" => Ok(Self::Focus(crate::host_delivery::Focus::default())),
            "delivery" => Ok(Self::Delivery(crate::host_delivery::Delivery::new(args))),
            "agentDelivery" => Ok(Self::AgentDelivery(
                crate::agent::delivery::DeliveryCoordinatorCore::new(),
            )),
            _ => TemplateSession::create(kind, args).map(Self::Template),
        }
    }

    pub fn event(
        &mut self,
        event: &str,
        args: Value,
        index: Option<&AppSession>,
    ) -> Result<Value, String> {
        match self {
            Self::Pins(pins) => pins.event(event, args),
            Self::TextInserter(state) => state.event(event, args),
            Self::SelectionGesture(state) => state.event(event, args),
            Self::SelectionRewrite(state) => state.event(event, args),
            Self::Verification(state) => state.event(event, args),
            Self::AskAttempts(state) => state.event(event, args),
            Self::Receipt(state) => state.event(event, args),
            Self::Conversation(state) => state.event(event, args),
            Self::ProviderCall {
                remaining,
                cancelled,
            } => {
                if event == "cancel" {
                    *cancelled = true;
                }
                let allowed = !*cancelled
                    && *remaining > 0
                    && (event == "next" || (event == "retry" && args["retryable"] == true));
                if allowed {
                    *remaining -= 1;
                }
                Ok(json!(allowed))
            }
            Self::ProviderStream(stream) => stream.event(event, args),
            Self::Delivery(delivery) => delivery.event(event, args),
            Self::AgentDelivery(coord) => coord.event(event, args),
            Self::Focus(focus) => focus.event(event, args),
            Self::Template(state) => {
                let index = match index {
                    Some(Self::Template(index)) => Some(index),
                    _ => None,
                };
                state.event(event, args, index)
            }
        }
    }
}

#[cfg(test)]
mod provider_call_tests {
    use super::*;

    #[test]
    fn purpose_policy_and_call_budget_preserve_retry_and_cancellation() {
        for (purpose, timeout, attempts) in [
            ("interactiveRewrite", 8, 2),
            ("drafting", 60, 1),
            ("connectivityProbe", 20, 1),
            ("unknown", 20, 1),
        ] {
            assert_eq!(
                crate::provider::rule("purpose", json!({"purpose":purpose})),
                json!({"timeout":timeout,"maxAttempts":attempts})
            );
            let args = json!({"purpose":purpose});
            let mut call = AppSession::create("providerCall", args.clone()).unwrap();
            assert_eq!(call.event("next", Value::Null, None).unwrap(), true);
            assert_eq!(
                call.event("retry", json!({"retryable":false}), None)
                    .unwrap(),
                false
            );
            assert_eq!(
                call.event("retry", json!({"retryable":true}), None)
                    .unwrap(),
                attempts == 2
            );
            assert_eq!(call.event("next", Value::Null, None).unwrap(), false);

            let mut cancelled = AppSession::create("providerCall", args).unwrap();
            assert_eq!(cancelled.event("cancel", Value::Null, None).unwrap(), false);
            assert_eq!(cancelled.event("next", Value::Null, None).unwrap(), false);
            assert_eq!(
                cancelled
                    .event("retry", json!({"retryable":true}), None)
                    .unwrap(),
                false
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_ranges_do_not_split_surrogates_or_wrap() {
        let text = "中😀e\u{301}";
        assert_eq!(utf16_range(text, 1, 2), Some(3..7));
        assert_eq!(utf16_range(text, 2, 1), None);
        assert_eq!(utf16_range(text, 1, 1), None);
        assert_eq!(utf16_range(text, 5, 0), Some(10..10));
        assert_eq!(utf16_range(text, usize::MAX, 1), None);
        assert_eq!(utf16_range("", 0, 0), Some(0..0));
    }

    #[test]
    fn per_app_override_preserves_exact_match_and_default() {
        let apps = vec!["com.example.Editor".into()];
        assert!(initial_ascii_mode("com.example.Editor", &apps, false));
        assert!(!initial_ascii_mode("com.example.editor", &apps, false));
        assert!(initial_ascii_mode("other", &apps, true));
    }
}
