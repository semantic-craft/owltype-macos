use super::*;

#[test]
fn test_deliver_params_validation() {
    assert_eq!(
        validate_deliver_params("req-123", "hello", Some(10_000)),
        Ok(())
    );
    assert_eq!(validate_deliver_params("", "hello", None), Err("requestId"));
    assert_eq!(
        validate_deliver_params("bad spaces", "hello", None),
        Err("requestId")
    );
    assert_eq!(validate_deliver_params("req-1", "", None), Err("text"));
    assert_eq!(
        validate_deliver_params("req-1", "a".repeat(20_001).as_str(), None),
        Err("text")
    );
    assert_eq!(
        validate_deliver_params("req-1", "ok", Some(4_999)),
        Err("timeoutMs")
    );
    assert_eq!(
        validate_deliver_params("req-1", "ok", Some(600_001)),
        Err("timeoutMs")
    );
}

#[test]
fn test_outcome_cache_ttl_and_trim() {
    let mut cache = OutcomeCache::new(600, 2);
    cache.store(
        "r1".to_string(),
        DeliverStatus::Delivered { verified: true },
        100,
    );
    cache.store("r2".to_string(), DeliverStatus::Cancelled, 200);

    assert_eq!(
        cache.get("r1", 300),
        Some(DeliverStatus::Delivered { verified: true })
    );

    // Expired after 600s
    assert_eq!(cache.get("r1", 800), None);

    // Trim capacity
    cache.store("r3".to_string(), DeliverStatus::Expired, 300);
    assert_eq!(cache.outcomes.len(), 2);
    assert!(!cache.outcomes.contains_key("r1"));
    assert!(cache.outcomes.contains_key("r2"));
    assert!(cache.outcomes.contains_key("r3"));
}

fn assert_finish_order(actions: &[DeliveryAction], expected_inv_id: u64) {
    let dismiss_pos = actions
        .iter()
        .position(|a| {
            matches!(
                a,
                DeliveryAction::DismissPreview { invocation_id } if *invocation_id == expected_inv_id
            )
        })
        .expect("expected DismissPreview");
    let finish_pos = actions
        .iter()
        .position(|a| {
            matches!(
                a,
                DeliveryAction::FinishInvocation { invocation_id } if *invocation_id == expected_inv_id
            )
        })
        .expect("expected FinishInvocation");
    let first_complete_pos = actions
        .iter()
        .position(|a| matches!(a, DeliveryAction::CompleteWaiter { .. }))
        .expect("expected CompleteWaiter");
    assert!(dismiss_pos < finish_pos);
    assert!(finish_pos < first_complete_pos);
}

#[test]
fn test_delivery_coordinator_state_machine() {
    let mut coord = DeliveryCoordinatorCore::new();

    let mut ancestors = BTreeSet::new();
    ancestors.insert(10);

    let actions = coord.handle_event(
        DeliveryEvent::SubmitRequest {
            request_id: "req-1".to_string(),
            text: "Text to write".to_string(),
            timeout_ms: Some(60_000),
            agent_name: "grok".to_string(),
            client_pid: 10,
            ancestors: ancestors.clone(),
            frontmost_pid: Some(20),
            is_secure_input: false,
            initial_bind: Ok(TargetInfo {
                target_id: 11,
                process_id: 20,
                application_name: "Notes".to_string(),
                is_terminated: false,
            }),
            waiter_id: 1,
        },
        100,
    );

    let bind_pos = actions
        .iter()
        .position(|a| {
            matches!(
                a,
                DeliveryAction::BindTarget {
                    invocation_id: 1,
                    target_id: 11,
                }
            )
        })
        .expect("expected BindTarget");
    let timeout_pos = actions
        .iter()
        .position(|a| {
            matches!(
                a,
                DeliveryAction::ScheduleTimeout {
                    invocation_id: 1,
                    ..
                }
            )
        })
        .expect("expected ScheduleTimeout");
    let preview_pos = actions
        .iter()
        .position(|a| {
            matches!(
                a,
                DeliveryAction::ShowPreview {
                    invocation_id: 1,
                    ..
                }
            )
        })
        .expect("expected ShowPreview");
    let target_pos = actions
        .iter()
        .position(|a| {
            matches!(
                a,
                DeliveryAction::ShowTarget {
                    invocation_id: 1,
                    name: Some(ref n),
                } if n == "Notes"
            )
        })
        .expect("expected ShowTarget");
    assert!(bind_pos < timeout_pos);
    assert!(timeout_pos < preview_pos);
    assert!(preview_pos < target_pos);

    let busy_actions = coord.handle_event(
        DeliveryEvent::SubmitRequest {
            request_id: "req-2".to_string(),
            text: "Other".to_string(),
            timeout_ms: None,
            agent_name: "grok".to_string(),
            client_pid: 10,
            ancestors: ancestors.clone(),
            frontmost_pid: Some(20),
            is_secure_input: false,
            initial_bind: Ok(TargetInfo {
                target_id: 12,
                process_id: 20,
                application_name: "Notes".to_string(),
                is_terminated: false,
            }),
            waiter_id: 2,
        },
        105,
    );
    assert_eq!(busy_actions.len(), 1);
    match &busy_actions[0] {
        DeliveryAction::RejectWaiter { waiter_id, error } => {
            assert_eq!(*waiter_id, 2);
            assert_eq!(error.code, ErrorCode::DeliveryBusy);
        }
        other => panic!("expected reject, got {other:?}"),
    }

    let write_actions = coord.handle_event(
        DeliveryEvent::UserDecision {
            invocation_id: 1,
            confirmed: true,
            frontmost_pid: Some(20),
            is_secure_input: false,
            rebind_if_needed: Ok(TargetInfo {
                target_id: 11,
                process_id: 20,
                application_name: "Notes".to_string(),
                is_terminated: false,
            }),
        },
        110,
    );
    assert!(write_actions.contains(&DeliveryAction::DismissPreview { invocation_id: 1 }));
    assert!(write_actions.contains(&DeliveryAction::PerformWrite {
        invocation_id: 1,
        target_id: 11,
        text: "Text to write".to_string(),
    }));

    let completion = |code: &str, terminated: bool| {
        json!({
            "event": {"event":"host_write_completed", "invocation_id":1,
                      "outcome_code":code, "target_terminated":terminated},
            "now_secs":112
        })
    };
    let mut legacy = completion("confirmed", false);
    legacy["event"]
        .as_object_mut()
        .unwrap()
        .remove("outcome_code");
    legacy["event"]["outcome"] = json!({"outcome":"confirmed"});
    assert!(coord.event("transition", legacy).is_err());

    use TargetChangedReason::*;
    let changed = |reason| DeliverStatus::TargetChanged { reason };
    for (code, terminated, status) in [
        (
            "confirmed",
            false,
            DeliverStatus::Delivered { verified: true },
        ),
        (
            "unverified",
            false,
            DeliverStatus::Delivered { verified: false },
        ),
        ("secure_input", false, changed(SecureInput)),
        ("unverifiable_target", false, changed(UnverifiableTarget)),
        ("missing_host", false, changed(NoTarget)),
        ("missing_host", true, changed(TargetQuit)),
        ("focus_changed", false, changed(FocusChanged)),
        ("expired", false, DeliverStatus::Expired),
        ("unknown", false, DeliverStatus::Cancelled),
    ] {
        let mut writing = coord.clone();
        let actions = writing
            .event("transition", completion(code, terminated))
            .unwrap();
        let result = DeliverResult::from_status("req-1".into(), status.clone(), false);
        assert!(
            actions
                .as_array()
                .unwrap()
                .contains(&json!(DeliveryAction::CompleteWaiter {
                    waiter_id: 1,
                    result
                })),
            "{code}"
        );
        assert_eq!(writing.outcomes.get("req-1", 115), Some(status));
    }

    let complete_actions = coord.handle_event(
        DeliveryEvent::HostWriteCompleted {
            invocation_id: 1,
            outcome_code: "confirmed".into(),
            target_terminated: false,
        },
        112,
    );
    assert!(complete_actions.contains(&DeliveryAction::CompleteWaiter {
        waiter_id: 1,
        result: DeliverResult::Delivered {
            request_id: "req-1".to_string(),
            verified: true,
            replayed: false,
        },
    }));
    assert_finish_order(&complete_actions, 1);

    let replay_actions = coord.handle_event(
        DeliveryEvent::SubmitRequest {
            request_id: "req-1".to_string(),
            text: "Text to write".to_string(),
            timeout_ms: None,
            agent_name: "grok".to_string(),
            client_pid: 10,
            ancestors,
            frontmost_pid: Some(20),
            is_secure_input: false,
            initial_bind: Ok(TargetInfo {
                target_id: 13,
                process_id: 20,
                application_name: "Notes".to_string(),
                is_terminated: false,
            }),
            waiter_id: 3,
        },
        115,
    );
    assert_eq!(
        replay_actions,
        vec![DeliveryAction::CompleteWaiter {
            waiter_id: 3,
            result: DeliverResult::Delivered {
                request_id: "req-1".to_string(),
                verified: true,
                replayed: true,
            },
        }]
    );
}

#[test]
fn test_delivery_coordinator_replayed_waiters() {
    let mut coord = DeliveryCoordinatorCore::new();
    let mut ancestors = BTreeSet::new();
    ancestors.insert(10);

    let a1 = coord.handle_event(
        DeliveryEvent::SubmitRequest {
            request_id: "req-1".to_string(),
            text: "Hello".to_string(),
            timeout_ms: None,
            agent_name: "grok".to_string(),
            client_pid: 10,
            ancestors: ancestors.clone(),
            frontmost_pid: Some(20),
            is_secure_input: false,
            initial_bind: Ok(TargetInfo {
                target_id: 1,
                process_id: 20,
                application_name: "Notes".to_string(),
                is_terminated: false,
            }),
            waiter_id: 1,
        },
        100,
    );
    assert!(a1.contains(&DeliveryAction::ShowPreview {
        invocation_id: 1,
        text: "Hello".to_string(),
        agent_name: "grok".to_string(),
    }));
    assert!(a1.contains(&DeliveryAction::BindTarget {
        invocation_id: 1,
        target_id: 1,
    }));

    let a2 = coord.handle_event(
        DeliveryEvent::SubmitRequest {
            request_id: "req-1".to_string(),
            text: "Hello".to_string(),
            timeout_ms: None,
            agent_name: "grok".to_string(),
            client_pid: 10,
            ancestors: ancestors.clone(),
            frontmost_pid: Some(20),
            is_secure_input: false,
            initial_bind: Ok(TargetInfo {
                target_id: 2,
                process_id: 20,
                application_name: "Notes".to_string(),
                is_terminated: false,
            }),
            waiter_id: 2,
        },
        105,
    );
    assert!(
        a2.is_empty(),
        "concurrent duplicate does not show second preview"
    );

    coord.handle_event(
        DeliveryEvent::UserDecision {
            invocation_id: 1,
            confirmed: true,
            frontmost_pid: Some(20),
            is_secure_input: false,
            rebind_if_needed: Ok(TargetInfo {
                target_id: 1,
                process_id: 20,
                application_name: "Notes".to_string(),
                is_terminated: false,
            }),
        },
        110,
    );

    let complete = coord.handle_event(
        DeliveryEvent::HostWriteCompleted {
            invocation_id: 1,
            outcome_code: "confirmed".into(),
            target_terminated: false,
        },
        112,
    );
    assert!(complete.contains(&DeliveryAction::CompleteWaiter {
        waiter_id: 1,
        result: DeliverResult::Delivered {
            request_id: "req-1".to_string(),
            verified: true,
            replayed: false,
        },
    }));
    assert!(complete.contains(&DeliveryAction::CompleteWaiter {
        waiter_id: 2,
        result: DeliverResult::Delivered {
            request_id: "req-1".to_string(),
            verified: true,
            replayed: true,
        },
    }));
    assert_finish_order(&complete, 1);
}

#[test]
fn test_delivery_coordinator_rejects_stale_invocation_callbacks() {
    let mut coord = DeliveryCoordinatorCore::default();
    assert_eq!(coord.next_invocation_id, 1);

    let mut ancestors = BTreeSet::new();
    ancestors.insert(10);

    let first = coord.handle_event(
        DeliveryEvent::SubmitRequest {
            request_id: "req-1".to_string(),
            text: "First".to_string(),
            timeout_ms: None,
            agent_name: "grok".to_string(),
            client_pid: 10,
            ancestors: ancestors.clone(),
            frontmost_pid: Some(20),
            is_secure_input: false,
            initial_bind: Ok(TargetInfo {
                target_id: 10,
                process_id: 20,
                application_name: "Notes".to_string(),
                is_terminated: false,
            }),
            waiter_id: 1,
        },
        100,
    );
    assert!(first.contains(&DeliveryAction::BindTarget {
        invocation_id: 1,
        target_id: 10,
    }));

    let cancelled = coord.handle_event(
        DeliveryEvent::UserDecision {
            invocation_id: 1,
            confirmed: false,
            frontmost_pid: Some(20),
            is_secure_input: false,
            rebind_if_needed: Err(TargetChangedReason::NoTarget),
        },
        101,
    );
    assert_finish_order(&cancelled, 1);

    let expired_now = 101 + OUTCOME_LIFETIME_SECS + 1;
    let second = coord.handle_event(
        DeliveryEvent::SubmitRequest {
            request_id: "req-1".to_string(),
            text: "Second".to_string(),
            timeout_ms: None,
            agent_name: "grok".to_string(),
            client_pid: 10,
            ancestors: ancestors.clone(),
            frontmost_pid: Some(10),
            is_secure_input: false,
            initial_bind: Err(TargetChangedReason::NoTarget),
            waiter_id: 2,
        },
        expired_now,
    );
    assert!(second.contains(&DeliveryAction::ShowPreview {
        invocation_id: 2,
        text: "Second".to_string(),
        agent_name: "grok".to_string(),
    }));
    assert!(!second
        .iter()
        .any(|action| matches!(action, DeliveryAction::BindTarget { .. })));
    assert_eq!(coord.next_invocation_id, 3);

    let busy = coord.handle_event(
        DeliveryEvent::SubmitRequest {
            request_id: "req-other".to_string(),
            text: "Other".to_string(),
            timeout_ms: None,
            agent_name: "grok".to_string(),
            client_pid: 10,
            ancestors: ancestors.clone(),
            frontmost_pid: Some(20),
            is_secure_input: false,
            initial_bind: Ok(TargetInfo {
                target_id: 99,
                process_id: 20,
                application_name: "Notes".to_string(),
                is_terminated: false,
            }),
            waiter_id: 3,
        },
        expired_now + 1,
    );
    assert!(!busy
        .iter()
        .any(|action| matches!(action, DeliveryAction::BindTarget { .. })));

    let duplicate = coord.handle_event(
        DeliveryEvent::SubmitRequest {
            request_id: "req-1".to_string(),
            text: "Second".to_string(),
            timeout_ms: None,
            agent_name: "grok".to_string(),
            client_pid: 10,
            ancestors,
            frontmost_pid: Some(20),
            is_secure_input: false,
            initial_bind: Ok(TargetInfo {
                target_id: 98,
                process_id: 20,
                application_name: "Notes".to_string(),
                is_terminated: false,
            }),
            waiter_id: 4,
        },
        expired_now + 2,
    );
    assert!(duplicate.is_empty());

    let activated = coord.handle_event(
        DeliveryEvent::ApplicationActivated {
            process_id: 20,
            own_pid: 999,
        },
        expired_now + 3,
    );
    assert!(activated.contains(&DeliveryAction::SchedulePoll {
        invocation_id: 2,
        interval_seconds: BIND_POLL_INTERVAL_SECS,
    }));

    assert!(coord
        .handle_event(
            DeliveryEvent::TimeoutFired { invocation_id: 1 },
            expired_now + 4
        )
        .is_empty());
    assert!(coord
        .handle_event(
            DeliveryEvent::UserDecision {
                invocation_id: 1,
                confirmed: true,
                frontmost_pid: Some(20),
                is_secure_input: false,
                rebind_if_needed: Err(TargetChangedReason::NoTarget),
            },
            expired_now + 4
        )
        .is_empty());
    assert!(coord
        .handle_event(
            DeliveryEvent::PollFired {
                invocation_id: 1,
                frontmost_pid: Some(20),
                bind_result: Ok(TargetInfo {
                    target_id: 77,
                    process_id: 20,
                    application_name: "Notes".to_string(),
                    is_terminated: false,
                }),
            },
            expired_now + 4
        )
        .is_empty());
    assert!(coord
        .handle_event(
            DeliveryEvent::LeaveSettleFired {
                invocation_id: 1,
                target_terminated: false,
            },
            expired_now + 4
        )
        .is_empty());
    assert!(coord
        .handle_event(
            DeliveryEvent::HostWriteCompleted {
                invocation_id: 1,
                outcome_code: "confirmed".into(),
                target_terminated: false,
            },
            expired_now + 4
        )
        .is_empty());
    assert!(coord
        .handle_event(
            DeliveryEvent::HostWriteCompleted {
                invocation_id: 2,
                outcome_code: "confirmed".into(),
                target_terminated: false,
            },
            expired_now + 4
        )
        .is_empty());

    let polled = coord.handle_event(
        DeliveryEvent::PollFired {
            invocation_id: 2,
            frontmost_pid: Some(20),
            bind_result: Ok(TargetInfo {
                target_id: 20,
                process_id: 20,
                application_name: "Notes".to_string(),
                is_terminated: false,
            }),
        },
        expired_now + 5,
    );
    assert!(polled.contains(&DeliveryAction::BindTarget {
        invocation_id: 2,
        target_id: 20,
    }));
    assert!(polled.contains(&DeliveryAction::ShowTarget {
        invocation_id: 2,
        name: Some("Notes".to_string()),
    }));

    let writing = coord.handle_event(
        DeliveryEvent::UserDecision {
            invocation_id: 2,
            confirmed: true,
            frontmost_pid: Some(20),
            is_secure_input: false,
            rebind_if_needed: Err(TargetChangedReason::NoTarget),
        },
        expired_now + 6,
    );
    assert!(writing.contains(&DeliveryAction::PerformWrite {
        invocation_id: 2,
        target_id: 20,
        text: "Second".to_string(),
    }));

    assert!(coord
        .handle_event(
            DeliveryEvent::HostWriteCompleted {
                invocation_id: 1,
                outcome_code: "confirmed".into(),
                target_terminated: false,
            },
            expired_now + 7
        )
        .is_empty());
    assert_eq!(coord.pending.as_ref().map(|p| p.invocation_id), Some(2));

    let completed = coord.handle_event(
        DeliveryEvent::HostWriteCompleted {
            invocation_id: 2,
            outcome_code: "confirmed".into(),
            target_terminated: false,
        },
        expired_now + 8,
    );
    assert_finish_order(&completed, 2);
    assert!(coord.pending.is_none());
}

#[test]
fn schema_deliver_bounds_match_bridge_schema_json() {
    let schema: Value = serde_json::from_str(include_str!(
        "../../../../../shared/contracts/agent-bridge/bridge.schema.json"
    ))
    .expect("valid bridge.schema.json");
    let props = &schema["$defs"]["deliverParams"]["properties"];
    let max_len = props["text"]["maxLength"].as_u64().unwrap() as usize;
    let min_timeout = props["timeoutMs"]["minimum"].as_u64().unwrap();
    let max_timeout = props["timeoutMs"]["maximum"].as_u64().unwrap();
    let default_timeout = props["timeoutMs"]["default"].as_u64().unwrap();

    assert_eq!(MAX_DELIVER_CHARS, max_len);
    assert_eq!(*DELIVER_TIMEOUT_RANGE_MS.start(), min_timeout);
    assert_eq!(*DELIVER_TIMEOUT_RANGE_MS.end(), max_timeout);
    assert_eq!(DEFAULT_DELIVER_TIMEOUT_MS, default_timeout);

    let within_text = "a".repeat(max_len);
    let too_long_text = "a".repeat(max_len + 1);
    assert_eq!(
        validate_deliver_params("req-1", &within_text, Some(default_timeout)),
        Ok(())
    );
    assert_eq!(
        validate_deliver_params("req-1", &too_long_text, Some(default_timeout)),
        Err("text")
    );
    assert_eq!(
        validate_deliver_params("req-1", "ok", Some(min_timeout)),
        Ok(())
    );
    assert_eq!(
        validate_deliver_params("req-1", "ok", Some(min_timeout - 1)),
        Err("timeoutMs")
    );
    assert_eq!(
        validate_deliver_params("req-1", "ok", Some(max_timeout)),
        Ok(())
    );
    assert_eq!(
        validate_deliver_params("req-1", "ok", Some(max_timeout + 1)),
        Err("timeoutMs")
    );
}
