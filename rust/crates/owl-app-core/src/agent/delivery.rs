//! Invocation-scoped delivery transitions and replay of completed outcomes.
use super::protocol::{DeliverResult, DeliverStatus, ErrorCode, ErrorObject, TargetChangedReason};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const MAX_DELIVER_CHARS: usize = 20_000;
const DEFAULT_DELIVER_TIMEOUT_MS: u64 = 120_000;
const DELIVER_TIMEOUT_RANGE_MS: std::ops::RangeInclusive<u64> = 5_000..=600_000;
const OUTCOME_LIFETIME_SECS: u64 = 600;
const STORED_OUTCOME_LIMIT: usize = 256;
const BIND_POLLS: u32 = 10;
const BIND_POLL_INTERVAL_SECS: f64 = 0.2;
const SLOW_BIND_POLL_INTERVAL_SECS: f64 = 0.5;
const LEAVE_SETTLE_SECS: f64 = 0.5;

fn validate_deliver_params(
    request_id: &str,
    text: &str,
    timeout_ms: Option<u64>,
) -> Result<(), &'static str> {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b".-_:".contains(&b);
    if !(1..=128).contains(&request_id.len()) || !request_id.bytes().all(allowed) {
        return Err("requestId");
    }
    if text.is_empty() || text.chars().count() > MAX_DELIVER_CHARS {
        return Err("text");
    }
    if let Some(ms) = timeout_ms {
        if !DELIVER_TIMEOUT_RANGE_MS.contains(&ms) {
            return Err("timeoutMs");
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
enum TemplateHostDeliveryOutcome {
    Confirmed,
    ConfirmedWithCursor(CursorPositionOutcome),
    AttemptedUnverified,
    OriginalPreservationUnverified,
    NotAttempted(DeliveryRejectionReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CursorPositionOutcome {
    Positioned,
    LeftAtEnd,
    PositionUnverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DeliveryRejectionReason {
    MissingHost,
    FocusNotRestored,
    TargetChanged,
    UnverifiableTarget,
    SecureInput,
    OriginalNotPreserved,
    SelectionNotPrepared,
}

fn map_host_delivery_outcome(
    outcome: &TemplateHostDeliveryOutcome,
    target_quit: bool,
) -> DeliverStatus {
    match outcome {
        TemplateHostDeliveryOutcome::Confirmed
        | TemplateHostDeliveryOutcome::ConfirmedWithCursor(_) => {
            DeliverStatus::Delivered { verified: true }
        }
        TemplateHostDeliveryOutcome::AttemptedUnverified
        | TemplateHostDeliveryOutcome::OriginalPreservationUnverified => {
            DeliverStatus::Delivered { verified: false }
        }
        TemplateHostDeliveryOutcome::NotAttempted(DeliveryRejectionReason::SecureInput) => {
            DeliverStatus::TargetChanged {
                reason: TargetChangedReason::SecureInput,
            }
        }
        TemplateHostDeliveryOutcome::NotAttempted(DeliveryRejectionReason::UnverifiableTarget) => {
            DeliverStatus::TargetChanged {
                reason: TargetChangedReason::UnverifiableTarget,
            }
        }
        TemplateHostDeliveryOutcome::NotAttempted(DeliveryRejectionReason::MissingHost) => {
            DeliverStatus::TargetChanged {
                reason: if target_quit {
                    TargetChangedReason::TargetQuit
                } else {
                    TargetChangedReason::NoTarget
                },
            }
        }
        TemplateHostDeliveryOutcome::NotAttempted(DeliveryRejectionReason::FocusNotRestored)
        | TemplateHostDeliveryOutcome::NotAttempted(DeliveryRejectionReason::TargetChanged)
        | TemplateHostDeliveryOutcome::NotAttempted(
            DeliveryRejectionReason::OriginalNotPreserved,
        )
        | TemplateHostDeliveryOutcome::NotAttempted(
            DeliveryRejectionReason::SelectionNotPrepared,
        ) => DeliverStatus::TargetChanged {
            reason: TargetChangedReason::FocusChanged,
        },
    }
}

fn map_outcome_code(outcome_code: &str, target_quit: bool) -> DeliverStatus {
    match outcome_code {
        "confirmed" | "confirmed_with_cursor" => DeliverStatus::Delivered { verified: true },
        "unverified" | "attempted_unverified" | "original_preservation_unverified" => {
            DeliverStatus::Delivered { verified: false }
        }
        "secure_input" => DeliverStatus::TargetChanged {
            reason: TargetChangedReason::SecureInput,
        },
        "unverifiable_target" => DeliverStatus::TargetChanged {
            reason: TargetChangedReason::UnverifiableTarget,
        },
        "missing_host" => DeliverStatus::TargetChanged {
            reason: if target_quit {
                TargetChangedReason::TargetQuit
            } else {
                TargetChangedReason::NoTarget
            },
        },
        "focus_changed"
        | "focus_not_restored"
        | "target_changed"
        | "original_not_preserved"
        | "selection_not_prepared" => DeliverStatus::TargetChanged {
            reason: TargetChangedReason::FocusChanged,
        },
        "expired" => DeliverStatus::Expired,
        _ => DeliverStatus::Cancelled,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StoredOutcome {
    status: DeliverStatus,
    at_secs: u64,
}

#[derive(Clone, Debug)]
struct OutcomeCache {
    outcomes: BTreeMap<String, StoredOutcome>,
    lifetime_secs: u64,
    limit: usize,
}

impl Default for OutcomeCache {
    fn default() -> Self {
        Self::new(OUTCOME_LIFETIME_SECS, STORED_OUTCOME_LIMIT)
    }
}

impl OutcomeCache {
    fn new(lifetime_secs: u64, limit: usize) -> Self {
        Self {
            outcomes: BTreeMap::new(),
            lifetime_secs,
            limit,
        }
    }

    fn get(&self, request_id: &str, now_secs: u64) -> Option<DeliverStatus> {
        let stored = self.outcomes.get(request_id)?;
        if stored.at_secs.saturating_add(self.lifetime_secs) >= now_secs {
            Some(stored.status.clone())
        } else {
            None
        }
    }

    fn store(&mut self, request_id: String, status: DeliverStatus, now_secs: u64) {
        self.drop_expired(now_secs);
        self.outcomes.insert(
            request_id,
            StoredOutcome {
                status,
                at_secs: now_secs,
            },
        );
        self.trim();
    }

    fn drop_expired(&mut self, now_secs: u64) {
        let oldest = now_secs.saturating_sub(self.lifetime_secs);
        self.outcomes.retain(|_, stored| stored.at_secs >= oldest);
    }

    fn trim(&mut self) {
        if self.outcomes.len() > self.limit {
            let mut by_time: Vec<(String, u64)> = self
                .outcomes
                .iter()
                .map(|(k, v)| (k.clone(), v.at_secs))
                .collect();
            by_time.sort_by_key(|(_, at)| *at);
            let to_remove = self.outcomes.len() - self.limit;
            for (key, _) in by_time.into_iter().take(to_remove) {
                self.outcomes.remove(&key);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct DeliveryWaiter {
    id: u64,
    replayed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct TargetInfo {
    #[serde(default)]
    target_id: u64,
    process_id: i32,
    application_name: String,
    is_terminated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
enum DeliveryPhase {
    WaitingForTarget,
    AwaitingInputSession { process_id: i32, polls_left: u32 },
    ReadyForUser,
    Leaving { target_process_id: i32 },
    Writing { target_process_id: i32 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PendingDelivery {
    invocation_id: u64,
    request_id: String,
    text: String,
    ancestors: BTreeSet<i32>,
    target: Option<TargetInfo>,
    phase: DeliveryPhase,
    waiters: Vec<DeliveryWaiter>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum DeliveryEvent {
    SubmitRequest {
        request_id: String,
        text: String,
        #[serde(default)]
        timeout_ms: Option<u64>,
        #[serde(default)]
        agent_name: String,
        client_pid: i32,
        ancestors: BTreeSet<i32>,
        #[serde(default)]
        frontmost_pid: Option<i32>,
        is_secure_input: bool,
        initial_bind: Result<TargetInfo, TargetChangedReason>,
        waiter_id: u64,
    },
    CancelWaiter {
        waiter_id: u64,
    },
    UserDecision {
        invocation_id: u64,
        confirmed: bool,
        #[serde(default)]
        frontmost_pid: Option<i32>,
        is_secure_input: bool,
        rebind_if_needed: Result<TargetInfo, TargetChangedReason>,
    },
    TimeoutFired {
        invocation_id: u64,
    },
    ApplicationActivated {
        process_id: i32,
        own_pid: i32,
    },
    PollFired {
        invocation_id: u64,
        #[serde(default)]
        frontmost_pid: Option<i32>,
        bind_result: Result<TargetInfo, TargetChangedReason>,
    },
    ApplicationTerminated {
        process_id: i32,
    },
    LeaveSettleFired {
        invocation_id: u64,
        target_terminated: bool,
    },
    HostWriteCompleted {
        invocation_id: u64,
        #[serde(default)]
        outcome: Option<TemplateHostDeliveryOutcome>,
        #[serde(default)]
        outcome_code: Option<String>,
        target_terminated: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum DeliveryAction {
    ShowPreview {
        invocation_id: u64,
        text: String,
        agent_name: String,
    },
    BindTarget {
        invocation_id: u64,
        target_id: u64,
    },
    ShowTarget {
        invocation_id: u64,
        name: Option<String>,
    },
    DismissPreview {
        invocation_id: u64,
    },
    ScheduleTimeout {
        invocation_id: u64,
        timeout_seconds: f64,
    },
    SchedulePoll {
        invocation_id: u64,
        interval_seconds: f64,
    },
    ScheduleLeaveSettle {
        invocation_id: u64,
        seconds: f64,
    },
    PerformWrite {
        invocation_id: u64,
        target_id: u64,
        text: String,
    },
    FinishInvocation {
        invocation_id: u64,
    },
    CompleteWaiter {
        waiter_id: u64,
        result: DeliverResult,
    },
    RejectWaiter {
        waiter_id: u64,
        error: ErrorObject,
    },
}

#[derive(Clone, Debug)]
pub struct DeliveryCoordinatorCore {
    outcomes: OutcomeCache,
    pending: Option<PendingDelivery>,
    next_invocation_id: u64,
}

impl Default for DeliveryCoordinatorCore {
    fn default() -> Self {
        Self::new()
    }
}

impl DeliveryCoordinatorCore {
    pub(crate) fn event(&mut self, event: &str, args: Value) -> Result<Value, String> {
        match event {
            "transition" | "event" => {
                let delivery_event = serde_json::from_value(args["event"].clone())
                    .map_err(|e| format!("invalid_delivery_event: {e}"))?;
                let now_secs = args["now_secs"].as_u64().unwrap_or(0);
                serde_json::to_value(self.handle_event(delivery_event, now_secs))
                    .map_err(|e| e.to_string())
            }
            _ => Err("invalid_event".into()),
        }
    }

    pub(crate) fn new() -> Self {
        Self {
            outcomes: OutcomeCache::default(),
            pending: None,
            next_invocation_id: 1,
        }
    }

    fn active_pending(&self, invocation_id: u64) -> Option<PendingDelivery> {
        self.pending
            .as_ref()
            .filter(|p| p.invocation_id == invocation_id)
            .cloned()
    }

    fn bind_target(
        actions: &mut Vec<DeliveryAction>,
        pending: &mut PendingDelivery,
        target: TargetInfo,
    ) {
        actions.push(DeliveryAction::BindTarget {
            invocation_id: pending.invocation_id,
            target_id: target.target_id,
        });
        actions.push(DeliveryAction::ShowTarget {
            invocation_id: pending.invocation_id,
            name: Some(target.application_name.clone()),
        });
        pending.target = Some(target);
    }

    fn handle_event(&mut self, event: DeliveryEvent, now_secs: u64) -> Vec<DeliveryAction> {
        let mut actions = Vec::new();

        match event {
            DeliveryEvent::SubmitRequest {
                request_id,
                text,
                timeout_ms,
                agent_name,
                ancestors,
                frontmost_pid,
                is_secure_input,
                initial_bind,
                waiter_id,
                ..
            } => {
                self.outcomes.drop_expired(now_secs);

                // 1. Check idempotency in outcome cache
                if let Some(status) = self.outcomes.get(&request_id, now_secs) {
                    actions.push(DeliveryAction::CompleteWaiter {
                        waiter_id,
                        result: DeliverResult::from_status(request_id, status, true),
                    });
                    return actions;
                }

                // 2. Check busy state
                if let Some(ref mut pending) = self.pending {
                    if pending.request_id == request_id {
                        pending.waiters.push(DeliveryWaiter {
                            id: waiter_id,
                            replayed: true,
                        });
                    } else {
                        actions.push(DeliveryAction::RejectWaiter {
                            waiter_id,
                            error: ErrorObject {
                                code: ErrorCode::DeliveryBusy,
                                message: "Another deliver_text request is waiting for confirmation"
                                    .to_string(),
                                data: None,
                            },
                        });
                    }
                    return actions;
                }

                // 3. Begin new pending request
                let invocation_id = self.next_invocation_id;
                self.next_invocation_id += 1;
                let timeout_sec = timeout_ms.unwrap_or(DEFAULT_DELIVER_TIMEOUT_MS) as f64 / 1000.0;
                let mut pending = PendingDelivery {
                    invocation_id,
                    request_id: request_id.clone(),
                    text: text.clone(),
                    ancestors: ancestors.clone(),
                    target: None,
                    phase: DeliveryPhase::WaitingForTarget,
                    waiters: vec![DeliveryWaiter {
                        id: waiter_id,
                        replayed: false,
                    }],
                };

                let is_ancestor = frontmost_pid
                    .map(|front| ancestors.contains(&front))
                    .unwrap_or(false);
                let initial_error = if !is_ancestor && !is_secure_input {
                    match initial_bind {
                        Ok(target) => {
                            actions.push(DeliveryAction::BindTarget {
                                invocation_id,
                                target_id: target.target_id,
                            });
                            pending.target = Some(target);
                            pending.phase = DeliveryPhase::ReadyForUser;
                            None
                        }
                        Err(reason) => Some(reason),
                    }
                } else {
                    None
                };

                actions.push(DeliveryAction::ScheduleTimeout {
                    invocation_id,
                    timeout_seconds: timeout_sec,
                });
                actions.push(DeliveryAction::ShowPreview {
                    invocation_id,
                    text: text.clone(),
                    agent_name,
                });

                if is_ancestor {
                    actions.push(DeliveryAction::ShowTarget {
                        invocation_id,
                        name: None,
                    });
                    self.pending = Some(pending);
                    return actions;
                }

                if is_secure_input {
                    self.finish(
                        &mut actions,
                        &pending,
                        DeliverStatus::TargetChanged {
                            reason: TargetChangedReason::SecureInput,
                        },
                        now_secs,
                    );
                    return actions;
                }

                if let Some(reason) = initial_error {
                    self.finish(
                        &mut actions,
                        &pending,
                        DeliverStatus::TargetChanged { reason },
                        now_secs,
                    );
                    return actions;
                }

                let app_name = pending.target.as_ref().map(|t| t.application_name.clone());
                actions.push(DeliveryAction::ShowTarget {
                    invocation_id,
                    name: app_name,
                });
                self.pending = Some(pending);
            }

            DeliveryEvent::CancelWaiter { waiter_id } => {
                if let Some(ref mut pending) = self.pending {
                    let before = pending.waiters.len();
                    pending.waiters.retain(|w| w.id != waiter_id);
                    if pending.waiters.len() < before
                        && pending.waiters.is_empty()
                        && !matches!(pending.phase, DeliveryPhase::Writing { .. })
                    {
                        let req = pending.clone();
                        self.finish(&mut actions, &req, DeliverStatus::Cancelled, now_secs);
                    }
                }
            }

            DeliveryEvent::UserDecision {
                invocation_id,
                confirmed,
                frontmost_pid,
                is_secure_input,
                rebind_if_needed,
            } => {
                let Some(mut pending) = self.active_pending(invocation_id) else {
                    return actions;
                };
                if matches!(pending.phase, DeliveryPhase::Writing { .. })
                    || matches!(pending.phase, DeliveryPhase::Leaving { .. })
                {
                    return actions;
                }

                if !confirmed {
                    self.finish(&mut actions, &pending, DeliverStatus::Cancelled, now_secs);
                    return actions;
                }

                // If confirmed, target must be bound
                if pending.target.is_none() {
                    if let Some(front) = frontmost_pid {
                        if !pending.ancestors.contains(&front) {
                            if let Ok(target) = rebind_if_needed {
                                Self::bind_target(&mut actions, &mut pending, target);
                            }
                        }
                    }
                    if pending.target.is_none() {
                        actions.push(DeliveryAction::ShowTarget {
                            invocation_id,
                            name: None,
                        });
                        self.pending = Some(pending);
                        return actions;
                    }
                }

                let target = pending.target.as_ref().unwrap();
                if target.is_terminated {
                    self.finish(
                        &mut actions,
                        &pending,
                        DeliverStatus::TargetChanged {
                            reason: TargetChangedReason::TargetQuit,
                        },
                        now_secs,
                    );
                    return actions;
                }
                if is_secure_input {
                    self.finish(
                        &mut actions,
                        &pending,
                        DeliverStatus::TargetChanged {
                            reason: TargetChangedReason::SecureInput,
                        },
                        now_secs,
                    );
                    return actions;
                }

                // Transition to writing
                pending.phase = DeliveryPhase::Writing {
                    target_process_id: target.process_id,
                };
                actions.push(DeliveryAction::DismissPreview { invocation_id });
                actions.push(DeliveryAction::PerformWrite {
                    invocation_id,
                    target_id: target.target_id,
                    text: pending.text.clone(),
                });
                self.pending = Some(pending);
            }

            DeliveryEvent::TimeoutFired { invocation_id } => {
                if let Some(pending) = self.active_pending(invocation_id) {
                    if !matches!(pending.phase, DeliveryPhase::Writing { .. })
                        && !matches!(pending.phase, DeliveryPhase::Leaving { .. })
                    {
                        self.finish(&mut actions, &pending, DeliverStatus::Expired, now_secs);
                    }
                }
            }

            DeliveryEvent::ApplicationActivated {
                process_id,
                own_pid,
            } => {
                let Some(mut pending) = self.pending.clone() else {
                    return actions;
                };

                let invocation_id = pending.invocation_id;
                if let Some(ref target) = pending.target {
                    if process_id != target.process_id
                        && process_id != own_pid
                        && !matches!(pending.phase, DeliveryPhase::Leaving { .. })
                        && !matches!(pending.phase, DeliveryPhase::Writing { .. })
                    {
                        pending.phase = DeliveryPhase::Leaving {
                            target_process_id: target.process_id,
                        };
                        actions.push(DeliveryAction::DismissPreview { invocation_id });
                        actions.push(DeliveryAction::ScheduleLeaveSettle {
                            invocation_id,
                            seconds: LEAVE_SETTLE_SECS,
                        });
                        self.pending = Some(pending);
                    }
                    return actions;
                }

                // Not yet bound
                if !pending.ancestors.contains(&process_id) && process_id != own_pid {
                    pending.phase = DeliveryPhase::AwaitingInputSession {
                        process_id,
                        polls_left: BIND_POLLS,
                    };
                    actions.push(DeliveryAction::SchedulePoll {
                        invocation_id,
                        interval_seconds: BIND_POLL_INTERVAL_SECS,
                    });
                    self.pending = Some(pending);
                }
            }

            DeliveryEvent::PollFired {
                invocation_id,
                frontmost_pid,
                bind_result,
            } => {
                let Some(mut pending) = self.active_pending(invocation_id) else {
                    return actions;
                };
                let DeliveryPhase::AwaitingInputSession {
                    process_id,
                    polls_left,
                } = pending.phase
                else {
                    return actions;
                };
                if frontmost_pid != Some(process_id) {
                    return actions;
                }

                if let Ok(target) = bind_result {
                    Self::bind_target(&mut actions, &mut pending, target);
                    pending.phase = DeliveryPhase::ReadyForUser;
                    self.pending = Some(pending);
                    return actions;
                }

                if polls_left > 0 {
                    pending.phase = DeliveryPhase::AwaitingInputSession {
                        process_id,
                        polls_left: polls_left - 1,
                    };
                    actions.push(DeliveryAction::SchedulePoll {
                        invocation_id,
                        interval_seconds: BIND_POLL_INTERVAL_SECS,
                    });
                } else {
                    pending.phase = DeliveryPhase::AwaitingInputSession {
                        process_id,
                        polls_left: 0,
                    };
                    actions.push(DeliveryAction::SchedulePoll {
                        invocation_id,
                        interval_seconds: SLOW_BIND_POLL_INTERVAL_SECS,
                    });
                }
                self.pending = Some(pending);
            }

            DeliveryEvent::ApplicationTerminated { process_id } => {
                if let Some(pending) = self.pending.clone() {
                    if let Some(ref target) = pending.target {
                        if target.process_id == process_id {
                            self.finish(
                                &mut actions,
                                &pending,
                                DeliverStatus::TargetChanged {
                                    reason: TargetChangedReason::TargetQuit,
                                },
                                now_secs,
                            );
                        }
                    }
                }
            }

            DeliveryEvent::LeaveSettleFired {
                invocation_id,
                target_terminated,
            } => {
                if let Some(pending) = self.active_pending(invocation_id) {
                    if matches!(pending.phase, DeliveryPhase::Leaving { .. }) {
                        let reason = if target_terminated {
                            TargetChangedReason::TargetQuit
                        } else {
                            TargetChangedReason::FocusChanged
                        };
                        self.finish(
                            &mut actions,
                            &pending,
                            DeliverStatus::TargetChanged { reason },
                            now_secs,
                        );
                    }
                }
            }

            DeliveryEvent::HostWriteCompleted {
                invocation_id,
                outcome,
                outcome_code,
                target_terminated,
            } => {
                if let Some(pending) = self.active_pending(invocation_id) {
                    if !matches!(pending.phase, DeliveryPhase::Writing { .. }) {
                        return actions;
                    }
                    let status = if let Some(code) = outcome_code.as_deref() {
                        map_outcome_code(code, target_terminated)
                    } else if let Some(out) = outcome {
                        map_host_delivery_outcome(&out, target_terminated)
                    } else {
                        DeliverStatus::Cancelled
                    };
                    self.finish(&mut actions, &pending, status, now_secs);
                }
            }
        }

        actions
    }

    fn finish(
        &mut self,
        actions: &mut Vec<DeliveryAction>,
        request: &PendingDelivery,
        status: DeliverStatus,
        now_secs: u64,
    ) {
        let invocation_id = request.invocation_id;
        self.pending = None;
        self.outcomes
            .store(request.request_id.clone(), status.clone(), now_secs);
        actions.push(DeliveryAction::DismissPreview { invocation_id });
        actions.push(DeliveryAction::FinishInvocation { invocation_id });

        for waiter in &request.waiters {
            actions.push(DeliveryAction::CompleteWaiter {
                waiter_id: waiter.id,
                result: DeliverResult::from_status(
                    request.request_id.clone(),
                    status.clone(),
                    waiter.replayed,
                ),
            });
        }
    }
}

pub(super) fn validate_params(args: Value) -> Result<Value, String> {
    let request_id = args["request_id"].as_str().unwrap_or("");
    let text = args["text"].as_str().unwrap_or("");
    let timeout_ms = args["timeout_ms"].as_u64();

    let result = validate_deliver_params(request_id, text, timeout_ms);
    let effective_ms = timeout_ms.unwrap_or(DEFAULT_DELIVER_TIMEOUT_MS);
    match result {
        Ok(()) => Ok(json!({
            "valid": true,
            "invalid_field": Value::Null,
            "effective_timeout_ms": effective_ms
        })),
        Err(field) => Ok(json!({
            "valid": false,
            "invalid_field": field,
            "effective_timeout_ms": effective_ms
        })),
    }
}

#[cfg(test)]
mod tests;
