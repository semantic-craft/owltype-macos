use super::*;

#[test]
fn capital_literal_rejects_old_online_answers_and_finishes_without_rewriting_capitals() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (scheme, input) in [
        (SchemeType::Quanpin, "niXhao"),
        (SchemeType::Shuangpin, "niXhc"),
    ] {
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
            options.helpcode = false;
        });
        type_text(&mut session, "ni");
        let query = session.online_query().unwrap();
        assert!(session.character(b'X', true).handled);
        type_text(&mut session, &input[3..]);
        assert!(session.online_query().is_none());
        assert!(!session.apply_online_candidate(
            &query,
            "合成旧响应",
            CandidateSource::CloudSuggestion
        ));
        assert_eq!(session.finish(0).commit.as_deref(), Some("你X好"));
        assert!(session.snapshot().preedit.is_empty());
    }
}

#[test]
fn accepting_an_online_answer_does_not_rebuild_the_live_query() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni");
    let query = session.online_query().expect("a quanpin query");
    let (accepted, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.apply_online_candidate(&query, "妮", CandidateSource::CloudSuggestion)
    });

    assert!(accepted);
    assert!(
        allocations <= 41,
        "在线回包校验不应重建完整查询，仍申请了 {allocations} 次分配"
    );
}

/// test_online_input_session.cpp:149-176 through the singular entry every cloud response takes: cloud at the second seat, AI at the end (the reference seated it third; input-runtime now shows the first AI row in the last slot of page one, #6888), a new cloud answer replaces the old one, and a word the list already holds or a non-online source is refused without touching the list.
#[test]
fn a_single_online_answer_takes_its_slot_and_refuses_duplicates() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',100),('ni','n','拟',90),('ni','n','妮',80),('ni','n','倪',70);",
    );
    let mut session = fixture.session();
    type_text(&mut session, "ni");
    let query = session.online_query().expect("a quanpin query");
    let at = |session: &Session, slot: usize| {
        let item = session.snapshot().candidates[slot].clone();
        (item.word.into_string(), item.source)
    };

    assert!(session.apply_online_candidate(&query, "泥", CandidateSource::CloudSuggestion));
    assert_eq!(
        at(&session, 1),
        ("泥".to_owned(), CandidateSource::CloudSuggestion)
    );
    assert!(session.apply_online_candidate(&query, "逆", CandidateSource::AiSuggestion));
    assert_eq!(
        at(&session, 5),
        ("逆".to_owned(), CandidateSource::AiSuggestion)
    );
    assert_eq!(words(&session), ["你", "泥", "拟", "妮", "倪", "逆"]);
    assert!(session.apply_online_candidate(&query, "呢", CandidateSource::CloudSuggestion));
    assert_eq!(
        at(&session, 1),
        ("呢".to_owned(), CandidateSource::CloudSuggestion)
    );
    assert!(!words(&session).contains(&"泥".to_owned()));

    let before = session.snapshot().candidates;
    assert!(!session.apply_online_candidate(&query, "你", CandidateSource::CloudSuggestion));
    assert_eq!(session.snapshot().candidates, before);
    assert!(!session.apply_online_candidate(&query, "腻", CandidateSource::Database));
    assert_eq!(session.snapshot().candidates, before);
}

#[test]
fn cloud_answer_replaces_its_fixed_pending_seat() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',100),('ni','n','拟',90),('ni','n','妮',80);",
    );
    let mut session = fixture.session();
    session.set_cloud_candidates_enabled(true);
    type_text(&mut session, "ni");
    let before = session.snapshot();
    assert_eq!(before.candidates[1].word, "☁");
    assert_eq!(before.candidate_sources[1], CandidateSource::CloudPending);

    let query = session.online_query().expect("a cloud query");
    assert!(session.apply_online_candidate(&query, "泥", CandidateSource::CloudSuggestion));
    let after = session.snapshot();
    assert_eq!(after.candidates[1].word, "泥");
    assert_eq!(after.candidate_sources[1], CandidateSource::CloudSuggestion);
    assert_eq!(&after.candidates[2..], &before.candidates[2..]);
}

#[test]
fn english_online_requires_opt_in_and_answers_enter_the_visible_list() {
    for dedicated in [true, false] {
        let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
        let mut session = generated_modes_session(&fixture);
        if dedicated {
            session.set_dedicated_english(true);
        } else {
            session.character(b'Y', true);
        }
        type_text(&mut session, "accessability");
        assert!(session.online_query().is_none());
        let local = words(&session);
        session.set_english_online_candidates_enabled(true);
        let query = session.online_query().unwrap();
        assert_eq!(query.mode, crate::OnlineInputMode::English);
        assert_eq!(query.query_text, "accessability");
        assert_eq!(query.cache_key, "english:accessability");
        assert!(query.pinyin_segments.is_empty());
        assert!(query.ai_eligible && query.cloud_eligible);
        assert!(session.apply_online_candidates(
            &query,
            &[
                "accessibility".into(),
                "accessibility".into(),
                "accessible".into()
            ],
            CandidateSource::AiSuggestion,
        ));
        assert_eq!(&words(&session)[..local.len()], local);
        assert_eq!(
            &words(&session)[local.len()..],
            ["accessibility", "accessible"]
        );
        let chosen = session.select(local.len());
        assert_eq!(chosen.commit.as_deref(), Some("accessibility"));
        assert!(!session.apply_online_candidate(
            &query,
            "accessible",
            CandidateSource::AiSuggestion
        ));
        assert!(session.online_query().is_none());
    }
}

#[test]
fn pinyin_refresh_reuses_request_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    let request = session.input.engine.request();
    let pointers = [
        request.raw_input.as_ptr(),
        request.raw_input_with_cases.as_ptr(),
        request.normalized_input.as_ptr(),
        request.raw_segmentation.as_ptr(),
        request.normalized_segmentation.as_ptr(),
        request.segmentation.as_ptr(),
    ];
    session.input.engine.handle_key(SchemeKey::Requery);
    let request = session.input.engine.request();
    assert_eq!(
        [
            request.raw_input.as_ptr(),
            request.raw_input_with_cases.as_ptr(),
            request.normalized_input.as_ptr(),
            request.raw_segmentation.as_ptr(),
            request.normalized_segmentation.as_ptr(),
            request.segmentation.as_ptr(),
        ],
        pointers
    );
}

/// `gi`、`wi` 这类拆不成合法音节的字母串走中英混输，本地没有可用的词时候选里只剩 emoji 行；云候选开着时引擎在第二格留一个占位席位（`CloudPending`）。Windows 候选窗不画这一行，席位坐到首位时整页一个高亮行也没有，`candidate_presentation` 抛出 `Invalid candidate highlight`，Server 在输入队列上停机（#11896）。引擎侧的兜底规则不能把席位或 AI 行提到首位。
#[test]
fn an_expressive_only_list_keeps_the_cloud_seat_off_the_lead() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_g VALUES('guan','g','关',300);",
    );
    Connection::open(fixture.path().join(assets::OTHER_DICTIONARY))
        .and_then(|connection| {
            connection.execute_batch(
                "CREATE TABLE emoji_pinyin(key TEXT,emoji TEXT,sort_order INTEGER);\
INSERT INTO emoji_pinyin VALUES('gift','🎁',10),('giraffe','🦒',20),('girl','👧',30);\
CREATE TABLE emoji(emoji TEXT PRIMARY KEY,keywords TEXT);\
INSERT INTO emoji VALUES('🎁','礼物 present'),('🦒','长颈鹿 animal'),('👧','女孩 person');",
            )
        })
        .expect("fixture msime-others.db");
    let mut session = fixture.session_with(|options| {
        options.expressive.emoji_candidates = true;
    });
    session.set_cloud_candidates_enabled(true);
    type_text(&mut session, "gi");
    let snapshot = session.snapshot();
    let seat = snapshot
        .candidate_sources
        .iter()
        .position(|source| *source == CandidateSource::CloudPending)
        .expect("a cloud seat");
    assert_ne!(seat, 0, "{:?}", words(&session));
    assert_eq!(
        snapshot.candidate_sources[0],
        CandidateSource::Emoji,
        "{:?}",
        words(&session)
    );
}

#[test]
fn a_cloud_answer_takes_slot_one_and_ai_rows_stay_last() {
    let fixture = Fixture::new(AI_ANSWER_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni");
    let query = session.online_query().expect("a quanpin query");
    assert!(session.apply_online_candidates(
        &query,
        &["智一".to_owned(), "智二".to_owned()],
        CandidateSource::AiSuggestion
    ));
    assert!(session.apply_online_candidate(&query, "云", CandidateSource::CloudSuggestion));
    assert_eq!(
        words(&session),
        ["你", "云", "拟", "妮", "倪", "智一", "智二"]
    );
}
