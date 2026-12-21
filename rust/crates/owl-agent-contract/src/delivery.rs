use crate::common::deserialize_some;
use serde::{Deserialize, Serialize};

/// Longest text `deliver_text` accepts, in Unicode scalar values.
pub const MAX_DELIVER_CHARS: usize = 20_000;
/// `deliver_text` confirmation window when the caller names none, and its bounds.
pub const DEFAULT_DELIVER_TIMEOUT_MS: u64 = 120_000;
pub const DELIVER_TIMEOUT_RANGE_MS: std::ops::RangeInclusive<u64> = 5_000..=600_000;

/// `request_id` is the caller's idempotency key: resubmitting it, also after a reconnect, never
/// writes twice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DeliverParams {
    pub request_id: String,
    pub text: String,
    #[serde(
        default,
        deserialize_with = "deserialize_some",
        skip_serializing_if = "Option::is_none"
    )]
    pub timeout_ms: Option<u64>,
}

impl DeliverParams {
    /// The first field that breaks the contract's bounds.
    pub fn validate(&self) -> Result<(), &'static str> {
        let id_ok = (1..=128).contains(&self.request_id.len())
            && self
                .request_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_:".contains(&b));
        if !id_ok {
            return Err("requestId");
        }
        if self.text.is_empty() || self.text.chars().count() > MAX_DELIVER_CHARS {
            return Err("text");
        }
        if self
            .timeout_ms
            .is_some_and(|ms| !DELIVER_TIMEOUT_RANGE_MS.contains(&ms))
        {
            return Err("timeoutMs");
        }
        Ok(())
    }

    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms.unwrap_or(DEFAULT_DELIVER_TIMEOUT_MS)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetChangedReason {
    FocusChanged,
    TargetQuit,
    SecureInput,
    NoTarget,
    UnverifiableTarget,
}

impl TargetChangedReason {
    pub const ALL: [TargetChangedReason; 5] = [
        TargetChangedReason::FocusChanged,
        TargetChangedReason::TargetQuit,
        TargetChangedReason::SecureInput,
        TargetChangedReason::NoTarget,
        TargetChangedReason::UnverifiableTarget,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DeliverStatus {
    Delivered { verified: bool },
    Cancelled,
    TargetChanged { reason: TargetChangedReason },
    Expired,
}

/// The closed set of `deliver_text` outcomes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeliverResult {
    #[serde(rename_all = "camelCase")]
    Delivered {
        request_id: String,
        verified: bool,
        replayed: bool,
    },
    #[serde(rename_all = "camelCase")]
    Cancelled { request_id: String, replayed: bool },
    #[serde(rename_all = "camelCase")]
    TargetChanged {
        request_id: String,
        reason: TargetChangedReason,
        replayed: bool,
    },
    #[serde(rename_all = "camelCase")]
    Expired { request_id: String, replayed: bool },
}

impl DeliverResult {
    pub const STATUSES: [&'static str; 4] = ["delivered", "cancelled", "target_changed", "expired"];

    pub fn status(&self) -> &'static str {
        match self {
            DeliverResult::Delivered { .. } => "delivered",
            DeliverResult::Cancelled { .. } => "cancelled",
            DeliverResult::TargetChanged { .. } => "target_changed",
            DeliverResult::Expired { .. } => "expired",
        }
    }

    pub fn from_status(request_id: String, status: DeliverStatus, replayed: bool) -> Self {
        match status {
            DeliverStatus::Delivered { verified } => DeliverResult::Delivered {
                request_id,
                verified,
                replayed,
            },
            DeliverStatus::Cancelled => DeliverResult::Cancelled {
                request_id,
                replayed,
            },
            DeliverStatus::TargetChanged { reason } => DeliverResult::TargetChanged {
                request_id,
                reason,
                replayed,
            },
            DeliverStatus::Expired => DeliverResult::Expired {
                request_id,
                replayed,
            },
        }
    }
}
