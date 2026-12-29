use super::*;

#[cfg(unix)]
#[test]
fn provider_connect_rejects_untrusted_filesystem_endpoints() {
    let root = private_tempdir();
    let socket = root.path().join("provider.sock");
    std::fs::write(&socket, b"synthetic").unwrap();
    assert!(UnixSocketProvider::new(&socket).connect().is_none());
    std::fs::remove_file(&socket).unwrap();

    let target = root.path().join("target.sock");
    let listener = UnixListener::bind(&target).unwrap();
    let alias = root.path().join("alias.sock");
    msime_path_trust::untrusted_symlink(&target, &alias).unwrap();
    assert!(UnixSocketProvider::new(&alias).connect().is_none());
    drop(listener);

    let outside = root.path().join("outside");
    let outside_nested = outside.join("nested");
    std::fs::create_dir_all(&outside_nested).unwrap();
    std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(&outside_nested, std::fs::Permissions::from_mode(0o700)).unwrap();
    let outside_socket = outside_nested.join("provider.sock");
    let listener = UnixListener::bind(&outside_socket).unwrap();
    let inside = root.path().join("inside");
    std::fs::create_dir(&inside).unwrap();
    msime_path_trust::untrusted_symlink(&outside, inside.join("linked")).unwrap();
    assert!(
        UnixSocketProvider::new(inside.join("linked/nested/provider.sock"))
            .connect()
            .is_none()
    );
    drop(listener);

    let socket = root.path().join("private.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(UnixSocketProvider::new(&socket).connect().is_none());
    drop(listener);
}

#[cfg(unix)]
#[test]
fn cloud_dictionary_provider_forwards_bounded_request() {
    let directory = private_tempdir();
    let socket = directory.path().join("cloud-dictionary.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(request["version"], 1);
        assert_eq!(request["kind"], "cloud_dictionary");
        assert_eq!(request["request"]["operation"], "changes");
        let mut stream = stream;
        std::io::Write::write_all(&mut stream, br#"{"changes":[],"next":0}"#).unwrap();
        std::io::Write::write_all(&mut stream, b"\n").unwrap();
    });
    let request = json!({"operation":"changes","after":0,"limit":1});
    let response = UnixSocketProvider::new(socket)
        .cloud_dictionary(request)
        .unwrap();
    assert_eq!(response["next"], 0);
    server.join().unwrap();
}

#[cfg(unix)]
#[test]
fn credential_test_provider_keeps_request_and_response_bounded() {
    let directory = private_tempdir();
    let socket = directory.path().join("online.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(request["version"], 1);
        assert_eq!(request["kind"], "credential_test");
        assert_eq!(request["query"]["service"], "ai.assistant");
        assert_eq!(request["query"]["config"]["provider"], "deepseek");
        let mut stream = stream;
        std::io::Write::write_all(
            &mut stream,
            br#"{"ok":true,"message":"configuration accepted"}"#,
        )
        .unwrap();
        std::io::Write::write_all(&mut stream, b"\n").unwrap();
    });
    let response = UnixSocketProvider::new(socket)
        .test_credential("ai.assistant", &json!({"provider":"deepseek"}))
        .unwrap();
    assert!(response.ok);
    assert_eq!(response.message, "configuration accepted");
    server.join().unwrap();

    assert!(
        UnixSocketProvider::new(directory.path().join("missing.sock"))
            .test_credential("unknown", &json!({}))
            .is_none()
    );
    assert!(
        UnixSocketProvider::new(directory.path().join("missing.sock"))
            .test_credential("voice.asr", &json!({"value":"x".repeat(16_384)}))
            .is_none()
    );
}

#[cfg(unix)]
#[test]
fn online_provider_forwards_the_ai_cache_probe_flag() {
    let mut query: OnlineQuery = serde_json::from_value(json!({
        "scheme": 0, "generation": 3, "identity": "identity", "query_text": "nihao",
        "cache_key": "cache", "pinyin_segments": ["ni", "hao"], "cloud_eligible": true,
        "ai_eligible": true, "cloud_candidates": false, "session_id": 5,
        "ai_assistant": {"enabled": true, "provider": "synthetic", "model": "synthetic-model",
                         "endpoint": "https://ai.invalid/v1/chat/completions"},
    }))
    .unwrap();
    // Absent in every document a host already produces, so only the Linux probe carries it.
    assert!(!query.ai_cache_only);
    assert!(serde_json::to_value(&query)
        .unwrap()
        .get("ai_cache_only")
        .is_none());
    query.ai_cache_only = true;

    let directory = private_tempdir();
    let socket = directory.path().join("online.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(request["kind"], "online");
        assert_eq!(request["query"]["ai_cache_only"], true);
        let mut stream = stream;
        std::io::Write::write_all(
            &mut stream,
            "{\"candidates\":[{\"text\":\"你好\",\"source\":1}]}\n".as_bytes(),
        )
        .unwrap();
    });
    assert_eq!(
        UnixSocketProvider::new(socket).query_candidates(query),
        Some(vec![("你好".to_owned(), 1)])
    );
    server.join().unwrap();
}

#[cfg(unix)]
#[test]
fn online_provider_deduplicates_before_enforcing_source_quota() {
    let directory = private_tempdir();
    let socket = directory.path().join("online.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(stream.try_clone().unwrap()),
            &mut line,
        )
        .unwrap();
        std::io::Write::write_all(
            &mut stream,
            "{\"candidates\":[{\"text\":\"重复\",\"source\":1},{\"text\":\"重复\",\"source\":1},{\"text\":\"甲\",\"source\":1},{\"text\":\"乙\",\"source\":1}]}\n".as_bytes(),
        )
        .unwrap();
    });
    let query: OnlineQuery = serde_json::from_value(json!({
        "scheme": 0,
        "generation": 1,
        "identity": "identity",
        "query_text": "nihao",
        "cache_key": "cache",
        "pinyin_segments": ["ni", "hao"],
        "cloud_eligible": true,
        "cloud_candidates": false,
        "ai_eligible": true,
        "session_id": 5,
        "ai_assistant": {
            "enabled": true,
            "provider": "synthetic",
            "model": "synthetic-model",
            "endpoint": "https://ai.invalid/v1/chat/completions",
            "candidate_limit": 3
        }
    }))
    .unwrap();
    assert_eq!(
        UnixSocketProvider::new(socket).query_candidates(query),
        Some(vec![
            ("重复".to_owned(), 1),
            ("甲".to_owned(), 1),
            ("乙".to_owned(), 1),
        ])
    );
    server.join().unwrap();
}

#[cfg(unix)]
#[test]
fn online_provider_uses_shared_custom_response_parser() {
    use msime_client_core::cloud::candidates::{
        build_request, CloudCandidatePreferences, CloudCandidateSource, CloudResponseFormat,
    };
    let directory = private_tempdir();
    let socket = directory.path().join("online.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(stream.try_clone().unwrap()),
            &mut line,
        )
        .unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(request["query"]["cloud_request"]["response_path"], "data.0");
        let reply = json!({"candidates": [], "cloud_response": r#"{"data":["合成套接字候选"]}"#})
            .to_string()
            + "\n";
        std::io::Write::write_all(&mut stream, reply.as_bytes()).unwrap();
    });
    let mut query: OnlineQuery = serde_json::from_value(json!({
        "scheme": 0, "generation": 1, "identity": "synthetic", "query_text": "nihao",
        "cache_key": "synthetic", "pinyin_segments": ["ni", "hao"], "cloud_eligible": true,
        "cloud_candidates": true, "ai_eligible": false, "session_id": 5
    }))
    .unwrap();
    query.cloud_request = build_request(
        &CloudCandidatePreferences {
            source: CloudCandidateSource::Custom,
            endpoint: "https://cloud.example.invalid/?q={query}".into(),
            response_format: CloudResponseFormat::JsonPath,
            cache_enabled: false,
            ..Default::default()
        },
        "nihao",
        false,
    );
    assert_eq!(
        UnixSocketProvider::new(socket).query_candidates(query),
        Some(vec![("合成套接字候选".into(), 0)])
    );
    server.join().unwrap();
}

#[cfg(unix)]
#[test]
fn online_provider_filtered_sources_keep_empty_result_unallocated() {
    let directory = private_tempdir();
    let socket = directory.path().join("online.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(stream.try_clone().unwrap()),
            &mut line,
        )
        .unwrap();
        std::io::Write::write_all(
            &mut stream,
            br#"{"candidates":[{"text":"cloud","source":0}]}"#,
        )
        .unwrap();
        std::io::Write::write_all(&mut stream, b"\n").unwrap();
    });
    let query: OnlineQuery = serde_json::from_value(json!({
        "scheme": 0,
        "generation": 1,
        "identity": "identity",
        "query_text": "nihao",
        "cache_key": "cache",
        "pinyin_segments": ["ni", "hao"],
        "cloud_eligible": true,
        "cloud_candidates": false,
        "ai_eligible": false,
        "session_id": 5
    }))
    .unwrap();
    let result = UnixSocketProvider::new(socket)
        .query_candidates(query)
        .unwrap();
    assert!(result.is_empty());
    assert_eq!(result.capacity(), 0);
    server.join().unwrap();
}

#[cfg(unix)]
#[test]
fn online_provider_rejects_control_characters_in_query_fields() {
    let directory = private_tempdir();
    let socket = directory.path().join("missing.sock");
    for field in ["ai_context", "query_text", "identity", "cache_key"] {
        let mut document = json!({
            "scheme": 0,
            "generation": 1,
            "identity": "identity",
            "query_text": "nihao",
            "cache_key": "cache",
            "pinyin_segments": ["ni", "hao"],
            "cloud_eligible": true,
            "ai_eligible": true,
            "session_id": 5,
            "ai_assistant": {"enabled": true, "candidate_limit": 1}
        });
        document[field] = json!("safe\u{0}text");
        let query: OnlineQuery = serde_json::from_value(document).unwrap();
        assert!(
            UnixSocketProvider::new(&socket)
                .query_candidates(query)
                .is_none(),
            "field {field} must reject control characters"
        );
    }
}

#[cfg(unix)]
#[test]
fn panel_provider_rejects_unsafe_text_and_handwriting_language() {
    let directory = private_tempdir();
    let socket = directory.path().join("missing.sock");
    assert!(UnixSocketProvider::new(&socket)
        .ai_test(
            "synthetic",
            "https://ai.invalid/v1",
            "model",
            "prompt\u{0}",
            "sample"
        )
        .is_none());
    assert!(UnixSocketProvider::new(&socket)
        .handwriting(HandwritingQuery {
            language: "zh\u{0}CN".into(),
            strokes: vec![vec![HandwritingPoint { x: 0.0, y: 0.0 }]],
        })
        .is_none());
    assert!(UnixSocketProvider::new(&socket)
        .handwriting(HandwritingQuery {
            language: "zh-CN".into(),
            strokes: vec![vec![HandwritingPoint {
                x: f32::NAN,
                y: 0.0,
            }]],
        })
        .is_none());
}

#[cfg(unix)]
#[test]
fn translation_provider_rejects_controls_at_the_socket_boundary() {
    let directory = private_tempdir();
    let request_socket = directory.path().join("translation-request.sock");
    let listener = UnixListener::bind(&request_socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let accepted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let server_done = done.clone();
    let server_accepted = accepted.clone();
    let server = std::thread::spawn(move || loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                server_accepted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                std::io::Write::write_all(
                    &mut stream,
                    br#"{"translations":[{"text":"safe","translation":"safe"}]}"#,
                )
                .unwrap();
                std::io::Write::write_all(&mut stream, b"\n").unwrap();
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if server_done.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(error) => panic!("translation fixture failed: {error}"),
        }
    });
    let provider = UnixSocketProvider::new(&request_socket);
    for codepoint in (0..=0x1f).chain(0x7f..=0x9f) {
        let control = char::from_u32(codepoint).unwrap();
        assert!(provider
            .translate(TranslationQuery {
                generation: 1,
                target_language: "en".into(),
                candidates: vec![format!("safe{control}")],
                sentence: false,
                provider: TranslationService::Tencent,
                translation_account: false,
                custom_translation: None,
                niutrans: None,
                ai_assistant: None,
            })
            .is_none());
    }
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    server.join().unwrap();
    assert_eq!(accepted.load(std::sync::atomic::Ordering::Relaxed), 0);

    let response_socket = directory.path().join("translation-response.sock");
    let listener = UnixListener::bind(&response_socket).unwrap();
    let server = std::thread::spawn(move || {
        let reply = |mut stream: std::os::unix::net::UnixStream, response: &str| {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            std::io::BufRead::read_line(&mut reader, &mut request).unwrap();
            std::io::Write::write_all(&mut stream, response.as_bytes()).unwrap();
            std::io::Write::write_all(&mut stream, b"\n").unwrap();
        };
        for codepoint in (0..=0x1f).chain(0x7f..=0x9f) {
            let (stream, _) = listener.accept().unwrap();
            let control = char::from_u32(codepoint).unwrap();
            let response = json!({
                "translations": [{"text":"safe","translation":format!("before{control}after")}]
            })
            .to_string();
            reply(stream, &response);
        }
        let (stream, _) = listener.accept().unwrap();
        reply(
            stream,
            r#"{"translations":[{"text":"safe","translation":"translated"}]}"#,
        );
    });
    let provider = UnixSocketProvider::new(response_socket);
    let query = TranslationQuery {
        generation: 1,
        target_language: "en".into(),
        candidates: vec!["safe".into()],
        sentence: false,
        provider: TranslationService::Tencent,
        translation_account: false,
        custom_translation: None,
        niutrans: None,
        ai_assistant: None,
    };
    for _ in (0..=0x1f).chain(0x7f..=0x9f) {
        assert!(provider.translate(query.clone()).is_none());
    }
    assert_eq!(
        provider.translate(query).unwrap(),
        vec![TranslationResult {
            text: "safe".into(),
            translation: "translated".into(),
        }]
    );
    server.join().unwrap();
}

#[test]
fn translation_query_carries_the_selected_service() {
    for (service, name) in [
        (TranslationService::Off, "none"),
        (TranslationService::Account, "account"),
        (TranslationService::Tencent, "tencent"),
        (TranslationService::NiuTrans, "niutrans"),
        (TranslationService::Custom, "custom"),
        (TranslationService::Ai, "ai"),
    ] {
        let document = json!({"generation": 1, "candidates": ["中"], "provider": name});
        let query: TranslationQuery = serde_json::from_value(document).unwrap();
        assert_eq!(query.provider, service);
        assert_eq!(serde_json::to_value(&query).unwrap()["provider"], name);
    }
    assert!(serde_json::from_value::<TranslationQuery>(
        json!({"generation": 1, "candidates": ["中"]})
    )
    .is_err());
    assert!(serde_json::from_value::<TranslationQuery>(
        json!({"generation": 1, "candidates": ["中"], "provider": "deepl"})
    )
    .is_err());
    let sentence: TranslationQuery = serde_json::from_value(json!({
        "generation": 1,
        "candidates": ["这是一个手动触发的整句翻译请求"],
        "sentence": true,
        "provider": "tencent"
    }))
    .unwrap();
    assert!(sentence.sentence);
    assert_eq!(serde_json::to_value(sentence).unwrap()["sentence"], true);
    let account: TranslationQuery = serde_json::from_value(json!({
        "generation": 1,
        "candidates": ["中"],
        "provider": "none",
        "translation_account": true
    }))
    .unwrap();
    assert!(account.translation_account);
    assert_eq!(
        serde_json::to_value(account).unwrap()["translation_account"],
        true
    );
}

#[cfg(unix)]
#[test]
fn sentence_translation_is_single_item_and_bounded() {
    let provider = UnixSocketProvider::new("/this/provider-does-not-exist");
    let too_long = TranslationQuery {
        generation: 1,
        target_language: "en".into(),
        candidates: vec!["中".repeat(513)],
        sentence: true,
        provider: TranslationService::Tencent,
        translation_account: false,
        custom_translation: None,
        niutrans: None,
        ai_assistant: None,
    };
    assert!(provider.translate(too_long).is_none());
    let two_items = TranslationQuery {
        generation: 1,
        target_language: "en".into(),
        candidates: vec!["第一句".into(), "第二句".into()],
        sentence: true,
        provider: TranslationService::Tencent,
        translation_account: false,
        custom_translation: None,
        niutrans: None,
        ai_assistant: None,
    };
    assert!(provider.translate(two_items).is_none());
}

#[cfg(unix)]
#[test]
fn translation_switched_off_never_reaches_the_provider() {
    let directory = private_tempdir();
    let socket = directory.path().join("translation-off.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let query = TranslationQuery {
        generation: 1,
        target_language: "en".into(),
        candidates: vec!["中".into()],
        sentence: false,
        provider: TranslationService::Off,
        translation_account: false,
        custom_translation: None,
        niutrans: None,
        ai_assistant: None,
    };
    assert_eq!(
        UnixSocketProvider::new(&socket).translate(query),
        Some(Vec::new())
    );
    assert!(
        listener.accept().is_err(),
        "a switched-off query connected to the provider"
    );
}

#[cfg(unix)]
#[test]
fn emoji_provider_rejects_control_characters_in_items() {
    let directory = private_tempdir();
    let socket = directory.path().join("emoji.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = String::new();
        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(stream.try_clone().unwrap()),
            &mut request,
        )
        .unwrap();
        std::io::Write::write_all(
            &mut stream,
            r#"{"items":[{"text":"😀","annotation":"bad\u0000annotation"}]}"#.as_bytes(),
        )
        .unwrap();
        std::io::Write::write_all(&mut stream, b"\n").unwrap();
    });
    let provider = UnixSocketProvider::new(socket);
    assert!(provider
        .emoji(EmojiPanelQuery {
            search: String::new(),
            category: String::new(),
            limit: 1,
        })
        .is_none());
    server.join().unwrap();
}

#[test]
fn display_page_moves_shortcuts_and_translation_query_to_the_shown_row() {
    // 宿主按宽度排出的一行跨过固定页（每页 3 个）：显示的是 4–7，`;` `'` 选这一行的第二、三个。
    for (key, slot) in [(b';', 1), (b'\'', 2)] {
        let mut runtime = second_third_runtime(10);
        let generation = runtime.view().generation;
        assert!(runtime.set_display_page(generation, vec![4, 5, 6, 7]));
        let texts: Vec<_> = runtime
            .translation_candidates()
            .unwrap()
            .candidates
            .into_iter()
            .map(|candidate| candidate.text)
            .collect();
        assert_eq!(texts, ["合成候选4", "合成候选5", "合成候选6", "合成候选7"]);
        let transition = runtime.dispatch(Action::PunctuationAscii(key)).unwrap();
        assert_eq!(transition.commit, Some(format!("合成候选{}", 4 + slot)));
    }
    // 显示的一行只有一个候选：没有第二、三个，键照原来的标点路径走，不选固定页里看不见的候选。
    for key in *b";'" {
        let mut runtime = second_third_runtime(10);
        let generation = runtime.view().generation;
        assert!(runtime.set_display_page(generation, vec![8]));
        let transition = runtime.dispatch(Action::PunctuationAscii(key)).unwrap();
        assert!(transition
            .commit
            .as_deref()
            .is_some_and(|text| text.ends_with(char::from(key))));
    }
}

// The AI context accumulator. Every host but Linux sent an empty context,
// so AI suggestions had to guess from the pinyin alone.
// The seating table in candidate_selection_policy.h places one candidate per provider, because the
// reference has one of each. A provider here answers with several - the AI limit reaches ten - and
// the first attempt at this treated everything past the first as a local candidate. That is not a
// cosmetic mistake: a local candidate is what takes the first seat, so the second AI suggestion was
// promoted over the first and landed on the space bar.
#[test]
fn several_candidates_from_one_provider_take_their_seat_as_a_group() {
    let seated = |words: &[&str], sources: Vec<u8>| {
        let mut runtime = Runtime::new(
            Fixture {
                scheme: 0,
                dedicated_english: false,
                key_grid: None,
                nine_key_spellings: Vec::new(),
                local_mode: "none".into(),
                words: words.iter().map(|word| (*word).into()).collect(),
                // The seating only runs on a snapshot whose parallel arrays all match, so the
                // codes have to be as long as the words for this to exercise anything.
                codes: (0..words.len()).map(|n| format!("code-{n}")).collect(),
                text: String::new(),
                snapshot_fails: false,
                balanced_openings: Vec::new(),
                cache_resets: 0,
                context_resets: 0,
                withheld: Vec::new(),
                sources,
                remaining_after_select: None,
                positions: Vec::new(),
                contests: Vec::new(),
                static_evidence: Vec::new(),
                reading: String::new(),
                spelling_symbols: String::new(),
                microsoft_shuangpin: false,
                first_page_rows: 0,
                grid_limit: 0,
                multilingual_conversion: None,
                edge_commits: None,
                grid_helpcode_constrained: false,
            },
            9,
        )
        .unwrap();
        runtime.focus(true).unwrap();
        type_key(&mut runtime)
            .view
            .candidates
            .into_iter()
            .map(|candidate| (candidate.text, candidate.annotation))
            .collect::<Vec<_>>()
    };

    // Chinese first, then the whole AI group in the order it arrived. The annotation travels with
    // its candidate, so it also says the parallel arrays were rotated together rather than the text
    // alone: 本地 arrived third and keeps "(2)".
    assert_eq!(
        seated(&["AI 一", "AI 二", "本地"], vec![3, 3, 0]),
        vec![
            ("本地".to_string(), "(2)".to_string()),
            ("AI 一".to_string(), "(0)".to_string()),
            ("AI 二".to_string(), "(1)".to_string()),
        ]
    );
    // Same for a cloud reply of more than one, and the AI group still follows the cloud group.
    assert_eq!(
        seated(&["云一", "云二", "AI", "本地"], vec![2, 2, 3, 0])
            .into_iter()
            .map(|(text, _)| text)
            .collect::<Vec<_>>(),
        vec!["本地", "云一", "云二", "AI"]
    );
    // 有云候选时英文排在云候选后面，第二条英文候选排在已入座的候选之后，不挤占任何位置。第一条 AI 候选坐第一页最后一格，这一页排不满时紧跟在其余行之后，第二条排在整个列表最后（#6888）。
    assert_eq!(
        seated(
            &["AI 一", "AI 二", "英一", "英二", "云", "本地"],
            vec![3, 3, 4, 4, 2, 0]
        )
        .into_iter()
        .map(|(text, _)| text)
        .collect::<Vec<_>>(),
        vec!["本地", "云", "英一", "英二", "AI 一", "AI 二"]
    );
}

// A single complete kana in Japanese romaji offers its hiragana and katakana as the first two local candidates, and the reference keeps that pair ahead of the cloud word (`JapaneseSingleKanaPairStaysAheadOfCloudCandidate`, which expects か, カ, then the cloud candidate). Anything else keeps the one-seat local prefix.
#[test]
fn japanese_single_kana_pair_stays_ahead_of_the_cloud_candidate() {
    let seated = |scheme: u8, reading: &str, words: &[&str], sources: Vec<u8>| {
        let mut runtime = Runtime::new(
            Fixture {
                scheme,
                local_mode: "none".into(),
                words: words.iter().map(|word| (*word).into()).collect(),
                codes: (0..words.len()).map(|n| format!("code-{n}")).collect(),
                sources,
                reading: reading.into(),
                ..Fixture::default()
            },
            9,
        )
        .unwrap();
        runtime.focus(true).unwrap();
        type_key(&mut runtime)
            .view
            .candidates
            .into_iter()
            .map(|candidate| candidate.text)
            .collect::<Vec<_>>()
    };
    let words = ["か", "カ", "蚊", "科"];

    assert_eq!(
        seated(3, "か", &words, vec![0, 0, 2, 0]),
        vec!["か", "カ", "蚊", "科"]
    );
    // Two kana are not a single-kana conversion, so the cloud word takes the second seat.
    assert_eq!(
        seated(3, "かき", &words, vec![0, 0, 2, 0]),
        vec!["か", "蚊", "カ", "科"]
    );
    // Pending romaji is an incomplete conversion.
    assert_eq!(
        seated(3, "k", &words, vec![0, 0, 2, 0]),
        vec!["か", "蚊", "カ", "科"]
    );
    // The rule belongs to the Japanese scheme only.
    assert_eq!(
        seated(0, "か", &words, vec![0, 0, 2, 0]),
        vec!["か", "蚊", "カ", "科"]
    );
    // With a single local candidate the two-seat prefix takes what there is.
    assert_eq!(seated(3, "か", &["か", "蚊"], vec![0, 2]), vec!["か", "蚊"]);
    assert_eq!(seated(3, "か", &["蚊", "か"], vec![2, 0]), vec!["か", "蚊"]);
}

// An English word the user fixed at position 1 keeps the first seat when online candidates arrive. That fixed position is the only way the Engine seats English ahead of a Chinese candidate, so Space commits the English word rather than the Chinese one.
#[test]
fn promoted_english_candidate_keeps_the_first_seat_with_cloud_and_ai() {
    let seated = |words: &[&str], sources: Vec<u8>| {
        let mut runtime = Runtime::new(
            Fixture {
                scheme: 0,
                dedicated_english: false,
                key_grid: None,
                nine_key_spellings: Vec::new(),
                local_mode: "none".into(),
                words: words.iter().map(|word| (*word).into()).collect(),
                codes: (0..words.len()).map(|n| format!("code-{n}")).collect(),
                text: String::new(),
                snapshot_fails: false,
                balanced_openings: Vec::new(),
                cache_resets: 0,
                context_resets: 0,
                withheld: Vec::new(),
                sources,
                remaining_after_select: None,
                positions: Vec::new(),
                contests: Vec::new(),
                static_evidence: Vec::new(),
                reading: String::new(),
                spelling_symbols: String::new(),
                microsoft_shuangpin: false,
                first_page_rows: 0,
                grid_limit: 0,
                multilingual_conversion: None,
                edge_commits: None,
                grid_helpcode_constrained: false,
            },
            9,
        )
        .unwrap();
        runtime.focus(true).unwrap();
        type_key(&mut runtime)
            .view
            .candidates
            .into_iter()
            .map(|candidate| candidate.text)
            .collect::<Vec<_>>()
    };

    assert_eq!(
        seated(
            &["GitHub", "个", "给", "云候选", "AI联想"],
            vec![4, 0, 0, 2, 3]
        ),
        vec!["GitHub", "个", "云候选", "给", "AI联想"]
    );
    // Only the Engine's first seat signals a promotion. An English candidate it placed after the leading Chinese one is seated behind the cloud candidate as usual; the AI candidate takes the last slot of the first page, here right after the other rows (#6888).
    assert_eq!(
        seated(
            &["个", "GitHub", "给", "云候选", "AI联想"],
            vec![0, 4, 0, 2, 3]
        ),
        vec!["个", "云候选", "GitHub", "给", "AI联想"]
    );
    // A promoted English word does not pull a second English candidate into the leading English seat; the rest wait behind the Chinese candidates.
    assert_eq!(
        seated(
            &["GitHub", "个", "Gitter", "给", "云候选"],
            vec![4, 0, 4, 0, 2]
        ),
        vec!["GitHub", "个", "云候选", "给", "Gitter"]
    );
}

#[test]
fn cloud_mixing_reserves_first_page_space_before_extra_english_rows() {
    for (count, page_size, ai, promoted, expected) in [
        (
            1,
            5,
            false,
            false,
            vec!["中", "云", "one", "文", "two", "three"],
        ),
        (
            3,
            5,
            false,
            false,
            vec!["中", "云", "one", "two", "three", "文"],
        ),
        (
            3,
            5,
            true,
            false,
            vec!["中", "云", "one", "two", "AI", "文", "three"],
        ),
        (
            3,
            3,
            false,
            false,
            vec!["中", "云", "one", "文", "two", "three"],
        ),
        (
            3,
            3,
            false,
            true,
            vec!["one", "中", "云", "文", "two", "three"],
        ),
        (
            3,
            5,
            true,
            true,
            vec!["one", "two", "中", "云", "AI", "文", "three"],
        ),
    ] {
        let mut words = vec!["中", "one", "文", "two", "three", "云"];
        let mut sources = vec![0, 4, 0, 4, 4, 2];
        if promoted {
            words.swap(0, 1);
            sources.swap(0, 1);
        }
        if ai {
            words.push("AI");
            sources.push(3);
        }
        let mut runtime = Runtime::new(
            Fixture {
                local_mode: "none".into(),
                words: words.iter().map(|word| (*word).into()).collect(),
                codes: (0..words.len())
                    .map(|index| format!("synthetic-{index}"))
                    .collect(),
                sources,
                ..Fixture::default()
            },
            page_size,
        )
        .unwrap();
        runtime.set_english_first_page_count(count);
        runtime.focus(true).unwrap();
        type_key(&mut runtime);
        let actual: Vec<_> = runtime
            .all_candidates()
            .candidates
            .into_iter()
            .map(|candidate| candidate.text)
            .collect();
        assert_eq!(
            actual, expected,
            "英文数={count}，首页={page_size}，AI={ai}，英文领先={promoted}"
        );
    }
}

/// 打拼音出符号的符号行和 emoji 行同一个来源（`CandidateSource::Emoji`），有云候选时按 emoji 的座位坐：第一行符号坐 emoji 座位（云候选之后），其余接在本地候选之后。这里锁定现状，免得以后有人只给 emoji 写特例。
#[test]
fn symbol_rows_take_the_emoji_seat_when_online_candidates_arrive() {
    let seated = |words: &[&str], sources: Vec<u8>| {
        let mut runtime = Runtime::new(
            Fixture {
                scheme: 0,
                local_mode: "none".into(),
                words: words.iter().map(|word| (*word).into()).collect(),
                codes: (0..words.len()).map(|n| format!("code-{n}")).collect(),
                sources,
                ..Fixture::default()
            },
            9,
        )
        .unwrap();
        runtime.focus(true).unwrap();
        type_key(&mut runtime)
            .view
            .candidates
            .into_iter()
            .map(|candidate| candidate.text)
            .collect::<Vec<_>>()
    };

    assert_eq!(
        seated(
            &["平方米", "㎡", "m²", "平方", "云候选"],
            vec![0, 6, 6, 0, 2]
        ),
        vec!["平方米", "云候选", "㎡", "平方", "m²"]
    );
}

// An English word the user fixed to a seat stays there when a cloud or AI reply arrives, as the reference's `FixedEnglishCandidateKeepsItsMixedCandidatePosition` expects. Without the fixed-English pass the seating would put it behind the online candidates.
#[test]
fn fixed_english_candidate_keeps_its_seat_when_online_candidates_arrive() {
    let runtime = |words: &[&str], sources: Vec<u8>, positions: Vec<u8>| {
        let mut runtime = Runtime::new(
            Fixture {
                local_mode: "none".into(),
                words: words.iter().map(|word| (*word).into()).collect(),
                codes: (0..words.len()).map(|n| format!("code-{n}")).collect(),
                sources,
                positions,
                reading: String::new(),
                ..Fixture::default()
            },
            9,
        )
        .unwrap();
        runtime.focus(true).unwrap();
        let page = type_key(&mut runtime).view.candidates;
        (runtime, page)
    };
    let texts = |page: &[Candidate]| {
        page.iter()
            .map(|candidate| candidate.text.clone())
            .collect::<Vec<_>>()
    };

    // Fixed to the first seat, with a cloud candidate.
    let (mut cloud_only, cloud_page) = runtime(
        &["个", "GitHub", "给", "云候选"],
        vec![0, 4, 0, 2],
        vec![0, 1, 0, 0],
    );
    assert_eq!(texts(&cloud_page), vec!["GitHub", "个", "云候选", "给"]);

    // Still first once an AI candidate joins the cloud one; the AI candidate takes the last slot of the first page, here right after the other rows (#6888).
    let (_, page) = runtime(
        &["个", "GitHub", "给", "云候选", "AI联想"],
        vec![0, 4, 0, 2, 3],
        vec![0, 1, 0, 0, 0],
    );
    assert_eq!(texts(&page), vec!["GitHub", "个", "云候选", "给", "AI联想"]);

    // Fixed to the third seat among local, AI and cloud candidates.
    let (_, page) = runtime(
        &["个", "GitHub", "AI联想", "云候选", "给"],
        vec![0, 4, 3, 2, 0],
        vec![0, 3, 0, 0, 0],
    );
    assert_eq!(texts(&page)[2], "GitHub");
    assert_eq!(texts(&page), vec!["个", "云候选", "GitHub", "给", "AI联想"]);

    // Picking the first seat commits the re-seated English word, not the Engine's first candidate.
    let done = cloud_only
        .dispatch(Action::Select(cloud_page[0].id))
        .unwrap();
    assert_eq!(done.commit.as_deref(), Some("GitHub"));
}

#[test]
fn online_provider_worker_is_bounded_and_filters_invalid_results() {
    let query = OnlineQuery {
        mode: msime_engine::OnlineInputMode::Pinyin,
        scheme: 0,
        generation: 4,
        identity: "identity".into(),
        query_text: "nihao".into(),
        cache_key: "cache".into(),
        pinyin_segments: vec!["ni".into(), "hao".into()],
        cloud_eligible: true,
        ai_eligible: true,
        cloud_candidates: true,
        cloud_request: None,
        session_id: 9,
        ai_context: String::new(),
        ai_assistant: None,
        ai_cache_only: false,
    };
    let worker = OnlineProviderWorker::spawn(1, |query| {
        if query.query_text == "nihao" {
            Some(("你好".into(), 0))
        } else {
            Some((String::new(), 7))
        }
    })
    .unwrap();
    assert!(worker.submit(query.clone()));
    let mut result = None;
    for _ in 0..100 {
        result = worker.try_recv();
        if result.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let result = result.expect("provider result");
    assert_eq!(result.query, query);
    assert_eq!(result.text, "你好");
    assert_eq!(result.source, 0);
    worker.shutdown();
}

#[test]
fn online_provider_worker_keeps_only_the_latest_completed_result() {
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let observed = std::sync::Arc::clone(&calls);
    let worker = OnlineProviderWorker::spawn(1, move |query| {
        observed.fetch_add(1, Ordering::SeqCst);
        Some((query.query_text.clone(), 0))
    })
    .unwrap();
    let query = |text: &str| OnlineQuery {
        mode: msime_engine::OnlineInputMode::Pinyin,
        scheme: 0,
        generation: 1,
        identity: "identity".into(),
        query_text: text.into(),
        cache_key: text.into(),
        pinyin_segments: vec![],
        cloud_eligible: true,
        ai_eligible: false,
        cloud_candidates: true,
        cloud_request: None,
        session_id: 9,
        ai_context: String::new(),
        ai_assistant: None,
        ai_cache_only: false,
    };
    assert!(worker.submit(query("first")));
    for _ in 0..100 {
        if calls.load(Ordering::SeqCst) >= 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(worker.submit(query("second")));
    for _ in 0..100 {
        if calls.load(Ordering::SeqCst) >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        worker.try_recv().map(|result| result.text),
        Some("second".into())
    );
    assert!(worker.try_recv().is_none());
    worker.shutdown();
}

#[test]
fn online_provider_worker_debounces_from_the_latest_submission() {
    let (called_tx, called_rx) = std::sync::mpsc::channel();
    let worker =
        OnlineProviderWorker::spawn_with_debounce(1, Duration::from_millis(1_000), move |query| {
            called_tx.send(query.query_text.clone()).unwrap();
            None
        })
        .unwrap();
    let query = |text: &str| OnlineQuery {
        mode: msime_engine::OnlineInputMode::Pinyin,
        scheme: 0,
        generation: 1,
        identity: text.into(),
        query_text: text.into(),
        cache_key: text.into(),
        pinyin_segments: vec![],
        cloud_eligible: true,
        ai_eligible: false,
        cloud_candidates: true,
        cloud_request: None,
        session_id: 9,
        ai_context: String::new(),
        ai_assistant: None,
        ai_cache_only: false,
    };

    // Warm up the thread, so the measured window tests debounce rather than startup.
    assert!(worker.submit(query("warmup")));
    assert_eq!(
        called_rx.recv_timeout(Duration::from_secs(3)).unwrap(),
        "warmup"
    );
    assert!(worker.submit(query("first")));
    // Submit 700 ms into a 1000 ms window. An old fixed deadline fires about
    // 300 ms later; a quiet-period debounce waits another full 1000 ms.
    std::thread::sleep(Duration::from_millis(700));
    assert!(worker.submit(query("second")));
    assert!(matches!(
        called_rx.recv_timeout(Duration::from_millis(600)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    assert_eq!(
        called_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        "second"
    );
    worker.shutdown();
}

#[test]
fn cloud_request_requires_eligible_query() {
    assert_eq!(
        WINDOWS_CLOUD_DEBOUNCE,
        std::time::Duration::from_millis(500)
    );
    let mut query = OnlineQuery {
        mode: msime_engine::OnlineInputMode::Pinyin,
        scheme: 0,
        generation: 1,
        identity: "x".into(),
        query_text: "ni".into(),
        cache_key: "x".into(),
        pinyin_segments: vec![],
        cloud_eligible: false,
        ai_eligible: false,
        cloud_candidates: true,
        cloud_request: None,
        session_id: 1,
        ai_context: String::new(),
        ai_assistant: None,
        ai_cache_only: false,
    };
    assert!(cloud_request_url(&query).is_none());
    query.cloud_eligible = true;
    assert!(cloud_request_url(&query)
        .unwrap()
        .contains("inputtools.google.com"));
    let response = serde_json::json!(["SUCCESS", [["ni", ["你"]]]]).to_string();
    // Korean never goes to a cloud provider, even with a query claiming eligibility.
    let korean = OnlineQuery {
        mode: msime_engine::OnlineInputMode::Pinyin,
        scheme: KOREAN_SCHEME,
        ..query.clone()
    };
    assert!(cloud_request_url(&korean).is_none());
    assert!(cloud_candidate_from_response(korean, response.as_bytes()).is_none());
    let result = cloud_candidate_from_response(query, response.as_bytes()).unwrap();
    assert_eq!(result.text, "你");
    assert_eq!(result.source, 0);
}

#[test]
fn online_provider_worker_rejects_zero_capacity_and_shutdowns_idle() {
    assert!(OnlineProviderWorker::spawn(0, |_| None).is_err());
    let worker = OnlineProviderWorker::spawn(1, |_| None).unwrap();
    worker.shutdown();
}

#[test]
fn online_candidate_changes_keep_only_existing_glosses() {
    for source in [0, 1] {
        for batch in [false, true] {
            for owned in [false, true] {
                let directory = tempfile::tempdir().unwrap();
                let session =
                    msime_engine::host::Session::new(&real_engine_options(directory.path()))
                        .unwrap();
                let mut runtime = Runtime::new(session, 5).unwrap();
                runtime.focus(true).unwrap();
                type_characters(&mut runtime, "ni");
                let query = runtime.online_query().unwrap().unwrap();
                assert!(runtime
                    .apply_online_candidate(&query, "合成 AI", 1)
                    .unwrap());
                let query = runtime.online_query().unwrap().unwrap();
                assert!(runtime.apply_online_candidate(&query, "合成云", 0).unwrap());
                let before = runtime.view();
                let retained = if source == 0 {
                    "合成 AI"
                } else {
                    "合成云"
                };
                let removed = if source == 0 {
                    "合成云"
                } else {
                    "合成 AI"
                };
                assert!(runtime.apply_translations(
                    before.generation,
                    [
                        ("合成 AI".into(), "ai-gloss".into()),
                        ("合成云".into(), "cloud-gloss".into()),
                        ("合成新".into(), "unrequested-gloss".into()),
                    ]
                ));
                let mut query = runtime.online_query().unwrap().unwrap();
                query.ai_assistant = Some(
                    serde_json::from_value(json!({"enabled": true, "candidate_limit": 1})).unwrap(),
                );
                let applied = match (batch, owned) {
                    (false, false) => runtime.apply_online_candidate(&query, "合成新", source),
                    (false, true) => runtime.apply_online_candidate_owned(query, "合成新", source),
                    (true, false) => {
                        runtime.apply_online_candidates(&query, &["合成新".into()], source)
                    }
                    (true, true) => {
                        runtime.apply_online_candidates_owned(query, &["合成新".into()], source)
                    }
                };
                assert!(
                    applied.unwrap(),
                    "source={source} batch={batch} owned={owned}"
                );
                let after = runtime.view();
                assert!(after.generation > before.generation);
                assert!(
                    after
                        .candidates
                        .iter()
                        .any(|row| row.text == retained && row.translation.is_some()),
                    "新在线候选不能清空仍在列表中的译文"
                );
                assert!(after
                    .candidates
                    .iter()
                    .any(|row| row.text == "合成新" && row.translation.is_none()));
                assert!(!runtime.translations.contains_key(removed));
                assert!(!runtime.translations.contains_key("合成新"));
                assert!(!runtime
                    .apply_translations(before.generation, [(retained.into(), "stale".into())]));
                assert!(matches!(
                    runtime.dispatch(Action::Select(before.candidates[0].id)),
                    Err(RuntimeError::StaleCandidate)
                ));
                runtime.clear_online_candidates(source).unwrap();
                assert!(runtime
                    .view()
                    .candidates
                    .iter()
                    .any(|row| row.text == retained && row.translation.is_some()));
                runtime
                    .dispatch(Action::Character {
                        value: b'h',
                        shift: false,
                    })
                    .unwrap();
                assert!(runtime.translations.is_empty());
            }
        }
    }
}

#[test]
fn online_gloss_retention_drops_everything_when_refresh_fails() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    let view = type_key(&mut runtime).view;
    assert!(runtime.apply_translations(view.generation, [("candidate-0".into(), "gloss".into())]));
    runtime.engine.snapshot_fails = true;
    assert!(runtime.refresh_online_candidates().is_err());
    assert!(runtime.translations.is_empty());
}

#[test]
fn translations_are_generation_scoped_and_exposed_on_candidates() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    let view = type_key(&mut runtime).view;
    assert!(
        !runtime.apply_translations(view.generation - 1, [("candidate-0".into(), "old".into())])
    );
    assert!(runtime.apply_translations(
        view.generation,
        [("candidate-0".into(), "translated".into())]
    ));
    assert_eq!(
        runtime.view().candidates[0].translation.as_deref(),
        Some("translated")
    );
    assert!(runtime.apply_translations(
        view.generation,
        [("candidate-1".into(), "second-gloss".into())]
    ));
    assert_eq!(
        runtime.view().candidates[0].translation.as_deref(),
        Some("translated"),
        "同代次部分回包不能清掉未回答词条的释义"
    );
    assert!(runtime.apply_translations(
        view.generation,
        [("candidate-0".into(), "updated-gloss".into())]
    ));
    assert_eq!(
        runtime.view().candidates[0].translation.as_deref(),
        Some("updated-gloss")
    );
    assert_eq!(
        runtime.view().candidates[1].translation.as_deref(),
        Some("second-gloss")
    );
    assert!(!runtime.apply_translations(view.generation - 1, []));
    assert!(runtime.view().candidates[0].translation.is_some());
    assert!(runtime.apply_translations(view.generation, []));
    assert!(runtime
        .view()
        .candidates
        .iter()
        .all(|candidate| candidate.translation.is_none()));
    assert!(runtime.apply_translations(
        view.generation,
        [("candidate-0".into(), "after-clear".into())]
    ));
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(runtime
        .view()
        .candidates
        .iter()
        .all(|candidate| candidate.translation.is_none()));
}

#[test]
fn special_source_rows_do_not_inherit_a_translation_for_the_same_text() {
    for source in [6, 7, 13, 14] {
        let mut runtime = runtime();
        runtime.engine.words = vec!["相同".into(), "相同".into()];
        runtime.engine.sources = vec![0, source];
        runtime.focus(true).unwrap();
        let view = type_key(&mut runtime).view;
        assert!(runtime.apply_translations(view.generation, [("相同".into(), "meaning".into())]));
        let rows = runtime.view().candidates;
        assert_eq!(rows[0].translation.as_deref(), Some("meaning"));
        assert_eq!(rows[1].translation, None, "source {source}");
    }
}

#[test]
fn translation_merges_do_not_accumulate_non_candidates() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    let view = type_key(&mut runtime).view;
    for (text, gloss, unrelated) in [
        ("candidate-0", "first", "not-requested-0"),
        ("candidate-1", "second", "not-requested-1"),
    ] {
        assert!(runtime.apply_translations(
            view.generation,
            [
                (text.into(), gloss.into()),
                (unrelated.into(), "unused".into())
            ]
        ));
    }
    assert_eq!(
        runtime.view().candidates[0].translation.as_deref(),
        Some("first")
    );
    assert_eq!(
        runtime.view().candidates[1].translation.as_deref(),
        Some("second")
    );
    assert_eq!(
        runtime.translations.len(),
        2,
        "同代次合并不能积累请求外词条"
    );
}

#[test]
fn command_translation_does_not_change_engine_after_generation_exhaustion() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = generated_mode_runtime(directory.path());
    character(&mut runtime, b'/');
    for value in *b"fyhello" {
        character(&mut runtime, value);
    }
    let mut query = runtime.command_translation().unwrap();
    runtime.generation = u64::MAX;
    query.generation = u64::MAX;
    let before = runtime.engine.snapshot().unwrap().candidates;

    assert!(matches!(
        runtime.apply_command_translation(&query, "合成译文"),
        Err(RuntimeError::IdentityExhausted)
    ));
    assert_eq!(runtime.engine.snapshot().unwrap().candidates, before);
}

/// 云联想的回包在组字没变时改写候选。用户还停在第一条时，高亮留在新的第一条；
/// 已经按 `+` 翻到下一页时，高亮留在那一页，不弹回第一页。再打一个字母仍从第一页开始。
#[test]
fn a_late_cloud_candidate_keeps_the_page_the_user_opened() {
    let mut paged = cloud_page_runtime();
    let second = paged.dispatch(Action::NextPage).unwrap().view;
    assert_eq!(second.page, 1);
    assert_eq!(second.candidates[0].text, "词5");
    push_cloud_candidate(&mut paged);
    paged.refresh().unwrap();
    let kept = paged.view();
    assert_eq!(kept.page, 1);
    assert!(kept
        .candidates
        .iter()
        .any(|candidate| candidate.text == "词5" && candidate.highlighted));
    assert!(kept
        .candidates
        .iter()
        .all(|candidate| candidate.text != "云联想"));
    assert_eq!(paged.cached.candidates[1], "云联想");

    let typed = paged
        .dispatch(Action::Character {
            value: b'b',
            shift: false,
        })
        .unwrap()
        .view;
    assert_eq!(typed.page, 0);
    assert!(typed.candidates[0].highlighted);

    let mut stayed = cloud_page_runtime();
    push_cloud_candidate(&mut stayed);
    stayed.refresh().unwrap();
    let home = stayed.view();
    assert_eq!(home.page, 0);
    assert_eq!(home.candidates[0].text, "词0");
    assert!(home.candidates[0].highlighted);
    assert_eq!(home.candidates[1].text, "云联想");
}

#[test]
fn translation_candidates_match_the_visible_page_without_full_rows() {
    let mut runtime = withholding_runtime(12, 8, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    let light = runtime.translation_candidates().unwrap();
    let view = runtime.view();
    assert_eq!(light.generation, view.generation);
    assert_eq!(light.scheme, view.scheme);
    assert_eq!(light.local_mode, view.local_mode);
    assert_eq!(light.candidates.len(), view.candidates.len());
    for (candidate, visible) in light.candidates.iter().zip(&view.candidates) {
        assert_eq!(candidate.text, visible.text);
        assert_eq!(candidate.source, visible.source);
    }
}

#[test]
fn clearing_online_candidates_does_not_change_engine_after_generation_exhaustion() {
    let directory = tempfile::tempdir().unwrap();
    let session = msime_engine::host::Session::new(&real_engine_options(directory.path())).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    type_characters(&mut runtime, "ni");
    let query = runtime.online_query().unwrap().unwrap();
    assert!(query.ai_eligible);
    assert!(runtime
        .apply_online_candidate(&query, "合成候选", 1)
        .unwrap());
    runtime.generation = u64::MAX;
    let before = runtime.engine.snapshot().unwrap().candidates;
    assert!(before.iter().any(|candidate| candidate == "合成候选"));

    assert!(matches!(
        runtime.clear_online_candidates(1),
        Err(RuntimeError::IdentityExhausted)
    ));
    assert_eq!(runtime.engine.snapshot().unwrap().candidates, before);
}

#[test]
fn online_candidates_do_not_change_engine_after_generation_exhaustion() {
    for batch in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let session =
            msime_engine::host::Session::new(&real_engine_options(directory.path())).unwrap();
        let mut runtime = Runtime::new(session, 5).unwrap();
        runtime.focus(true).unwrap();
        type_characters(&mut runtime, "ni");
        let mut query = runtime.online_query().unwrap().unwrap();
        query.ai_assistant =
            Some(serde_json::from_value(json!({"enabled": true, "candidate_limit": 1})).unwrap());
        runtime.generation = u64::MAX;
        let before = runtime.engine.snapshot().unwrap().candidates;

        let result = if batch {
            runtime.apply_online_candidates(&query, &["合成候选".into()], 1)
        } else {
            runtime.apply_online_candidate(&query, "合成候选", 1)
        };
        assert!(matches!(result, Err(RuntimeError::IdentityExhausted)));
        assert_eq!(runtime.engine.snapshot().unwrap().candidates, before);
    }
}

#[test]
fn the_full_list_seats_online_candidates_as_paging_does_and_retires_page_ids() {
    // The released tail carries a cloud candidate. Paging seats it second; the panel has to agree,
    // and the page drawn before the release must not select by the reordered seats.
    let with_cloud = || {
        let mut runtime = withholding_runtime(12, 8, 5);
        runtime.engine.sources = (0..20).map(|n| if n == 15 { 2 } else { 0 }).collect();
        runtime.engine.codes = vec![String::new(); 20];
        runtime.focus(true).unwrap();
        runtime
    };
    let mut runtime = with_cloud();
    let page = type_key(&mut runtime).view;
    let panel = runtime.all_candidates();
    assert_eq!(panel.candidates.len(), 20);
    assert_eq!(panel.candidates[1].text, "candidate-15");
    assert_eq!(panel.generation, page.generation + 1);
    assert!(matches!(
        runtime.dispatch(Action::Select(page.candidates[1].id)),
        Err(RuntimeError::StaleCandidate)
    ));

    let mut paged = with_cloud();
    type_key(&mut paged);
    for _ in 0..3 {
        paged.dispatch(Action::NextPage).unwrap();
    }
    let texts = |snapshot: CandidateSnapshot| -> Vec<String> {
        snapshot.candidates.into_iter().map(|c| c.text).collect()
    };
    assert_eq!(texts(paged.all_candidates()), texts(panel));
}

#[test]
fn a_busy_provider_keeps_only_the_newest_completed_result() {
    let query = |text: &str| OnlineQuery {
        mode: msime_engine::OnlineInputMode::Pinyin,
        scheme: 0,
        generation: 1,
        identity: text.into(),
        query_text: text.into(),
        cache_key: text.into(),
        pinyin_segments: vec![],
        cloud_eligible: true,
        ai_eligible: false,
        cloud_candidates: true,
        cloud_request: None,
        session_id: 1,
        ai_context: String::new(),
        ai_assistant: None,
        ai_cache_only: false,
    };
    let (started, first_running) = std::sync::mpsc::channel::<String>();
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = std::sync::Mutex::new(gate);
    let worker = OnlineProviderWorker::spawn(1, move |query: &OnlineQuery| {
        started.send(query.query_text.clone()).unwrap();
        if query.query_text == "completion-barrier" {
            return None;
        }
        if query.query_text == "ni" {
            gate.lock().unwrap().recv().unwrap();
        }
        Some((query.query_text.clone(), 0))
    })
    .unwrap();
    assert!(worker.submit(query("ni")));
    assert_eq!(
        first_running.recv_timeout(Duration::from_secs(5)).unwrap(),
        "ni"
    );
    for text in ["nih", "niha", "nihao"] {
        assert!(worker.submit(query(text)));
    }
    release.send(()).unwrap();
    assert_eq!(
        first_running.recv_timeout(Duration::from_secs(5)).unwrap(),
        "nihao"
    );
    // 下一请求开始时，前一请求的结果已写入槽；屏障请求不产生新结果。
    assert!(worker.submit(query("completion-barrier")));
    assert_eq!(
        first_running.recv_timeout(Duration::from_secs(5)).unwrap(),
        "completion-barrier"
    );
    assert_eq!(
        worker.try_recv().map(|result| result.text),
        Some("nihao".into())
    );
    assert!(worker.try_recv().is_none());
    worker.shutdown();
}

#[test]
fn cloud_switch_invalidates_candidate_ids_in_both_directions() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = ai_answer_runtime(directory.path(), 5);
    type_characters(&mut runtime, "ni");
    for enabled in [true, false] {
        let before = runtime.view();
        let old = before.candidates[2].id;
        runtime.set_cloud_candidates_enabled(enabled).unwrap();
        let after = runtime.view();
        assert_eq!(after.candidates.iter().any(|row| row.text == "☁"), enabled);
        assert!(after.generation > before.generation);
        assert!(matches!(
            runtime.dispatch(Action::Select(old)),
            Err(RuntimeError::StaleCandidate)
        ));
        assert_eq!(runtime.view().editing_text, "ni");
    }
    let after = runtime.view();
    let selected = runtime
        .dispatch(Action::Select(after.candidates[0].id))
        .unwrap();
    assert_eq!(
        selected.commit.as_deref(),
        Some(after.candidates[0].text.as_str())
    );
}

#[test]
fn cloud_switch_repeated_value_preserves_candidate_ids() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = ai_answer_runtime(directory.path(), 5);
    type_characters(&mut runtime, "ni");
    for enabled in [true, false] {
        runtime.set_cloud_candidates_enabled(enabled).unwrap();
        let before = runtime.view();
        runtime.set_cloud_candidates_enabled(enabled).unwrap();
        assert_eq!(
            serde_json::to_value(runtime.view()).unwrap(),
            serde_json::to_value(before).unwrap()
        );
    }
}

#[test]
fn cloud_switch_does_not_change_engine_after_generation_exhaustion() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = ai_answer_runtime(directory.path(), 5);
    type_characters(&mut runtime, "ni");
    runtime.generation = u64::MAX;
    let before = runtime.engine.snapshot().unwrap();
    assert!(matches!(
        runtime.set_cloud_candidates_enabled(true),
        Err(RuntimeError::IdentityExhausted)
    ));
    assert_eq!(runtime.engine.snapshot().unwrap(), before);
    runtime.set_cloud_candidates_enabled(false).unwrap();
    assert_eq!(runtime.engine.snapshot().unwrap(), before);
}

#[test]
fn contacts_stay_first_and_adjacent_with_online_rows() {
    for page_size in [1, 2, 9] {
        let mut runtime = runtime();
        runtime.engine.words = vec![
            "合成甲".into(),
            "合成甲 202-555-0101".into(),
            "字典词".into(),
            "云词".into(),
            "智能词".into(),
            "synthetic".into(),
        ];
        runtime.engine.sources = vec![16, 16, 0, 2, 3, 4];
        runtime.engine.codes = vec!["a".into(); 6];
        runtime.engine.positions = vec![0, 0, 0, 0, 0, 1];
        runtime.set_page_size(page_size).unwrap();
        runtime.focus(true).unwrap();
        type_key(&mut runtime);
        let rows = runtime.all_candidates().candidates;
        assert_eq!(rows[0].text, "合成甲");
        assert_eq!(rows[1].text, "合成甲 202-555-0101", "page size {page_size}");
        let selected = runtime
            .dispatch(Action::SelectAnyCandidate(rows[1].id))
            .unwrap();
        assert_eq!(selected.commit.as_deref(), Some("合成甲 202-555-0101"));
    }
}

#[test]
fn english_online_runtime_keeps_local_order_places_ai_and_commits_the_answer() {
    for dedicated in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let options = real_engine_options(directory.path());
        let english = std::path::Path::new(&options.dictionaries).join("msime-english.db");
        msime_engine::ensure_english_schema(&english).unwrap();
        let connection = rusqlite::Connection::open(english).unwrap();
        for (index, word) in ["Hello", "Help", "Helmet", "Hero", "Heron", "Hedge", "Herd"]
            .iter()
            .enumerate()
        {
            connection
                .execute(
                    "INSERT INTO english_words VALUES(?1,?2,?3)",
                    rusqlite::params![word.to_lowercase(), word, 100 - index as i64],
                )
                .unwrap();
        }
        drop(connection);
        let session = msime_engine::host::Session::new(&options).unwrap();
        let mut runtime = Runtime::new(session, 5).unwrap();
        runtime.focus(true).unwrap();
        if dedicated {
            runtime.set_dedicated_english(true).unwrap();
        } else {
            runtime
                .dispatch(Action::Character {
                    value: b'Y',
                    shift: true,
                })
                .unwrap();
        }
        type_characters(&mut runtime, "he");
        assert!(runtime.online_query().unwrap().is_none());
        let local = texts(&runtime.view());
        assert!(local.len() >= 5, "dedicated={dedicated}: {local:?}");
        runtime.seed_context("Synthetic preceding sentence.");
        runtime.set_english_online_candidates_enabled(true).unwrap();
        let mut query = runtime.online_query().unwrap().unwrap();
        assert_eq!(query.mode, msime_engine::OnlineInputMode::English);
        assert_eq!(query.ai_context, "Synthetic preceding sentence.");
        query.ai_assistant =
            Some(serde_json::from_value(json!({"enabled": true, "candidate_limit": 2})).unwrap());
        assert!(runtime
            .apply_online_candidates(&query, &["Helpful".into(), "Health".into()], 1)
            .unwrap());
        let page = texts(&runtime.view());
        assert_eq!(&page[..4], &local[..4]);
        assert_eq!(page[4], "Helpful");
        let chosen = runtime.view().candidates[4].id;
        let transition = runtime.dispatch(Action::Select(chosen)).unwrap();
        assert_eq!(transition.commit.as_deref(), Some("Helpful"));
        assert!(!runtime.apply_online_candidate(&query, "Health", 1).unwrap());
    }
}

#[test]
fn english_online_runtime_revocation_and_blur_reject_pending_answers() {
    let directory = tempfile::tempdir().unwrap();
    let session = msime_engine::host::Session::new(&real_engine_options(directory.path())).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    runtime.set_dedicated_english(true).unwrap();
    runtime.set_english_online_candidates_enabled(true).unwrap();
    type_characters(&mut runtime, "accessability");
    let query = runtime.online_query().unwrap().unwrap();
    assert!(runtime
        .apply_online_candidate(&query, "accessibility", 1)
        .unwrap());
    runtime
        .set_english_online_candidates_enabled(false)
        .unwrap();
    assert!(runtime.online_query().unwrap().is_none());
    assert!(!texts(&runtime.view()).contains(&"accessibility".into()));
    runtime.set_english_online_candidates_enabled(true).unwrap();
    assert!(!runtime
        .apply_online_candidate(&query, "accessibility", 1)
        .unwrap());
    let query = runtime.online_query().unwrap().unwrap();
    runtime.focus(false).unwrap();
    assert!(!runtime
        .apply_online_candidate(&query, "accessibility", 1)
        .unwrap());
}
