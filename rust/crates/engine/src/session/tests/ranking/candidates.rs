use super::*;

#[test]
fn selecting_a_candidate_does_not_clone_unused_sentence_words() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.learning = false;
        options.personal_context = false;
    });
    type_text(&mut session, "nihao");
    let index = index_of(&session, "你好");
    session.input.mixed_candidates[index].sentence_words = vec!["你".to_owned(), "好".to_owned()];

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.select(index));

    assert_eq!(result.commit.as_deref(), Some("你好"));
    assert!(
        allocations <= 35,
        "选择候选不应复制未使用的行字段，却产生了 {allocations} 次分配"
    );
}

#[test]
fn selecting_an_unsupported_candidate_does_not_clone_its_row() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    assert!(session.character(b'Y', true).handled);
    let before = session.snapshot();
    assert_eq!(before.candidate_sources, [CandidateSource::Fallback]);

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.select(0));

    assert!(result.handled && result.diagnostic.is_none());
    assert_eq!(result.commit.as_deref(), Some("Y"));
    assert!(session.snapshot().preedit.is_empty());
    assert!(
        allocations <= 3,
        "选择不可编辑候选产生了 {allocations} 次分配"
    );
}

#[test]
fn fixing_an_unsupported_candidate_does_not_clone_the_full_row() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.local_modes.temporary_english = true);
    assert!(session.character(b'Y', true).handled);
    assert_eq!(
        session.snapshot().candidates[0].source,
        CandidateSource::Fallback
    );

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.fix_position(0, 1));

    assert!(!result.handled && result.diagnostic.is_none(), "{result:?}");
    assert_eq!(
        allocations, 0,
        "fixing an unsupported candidate allocated {allocations} buffers"
    );
}

#[test]
fn backspacing_away_the_rest_abandons_the_phrase() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "xi'te'le");
    select_word(&mut session, "西");
    while !session.snapshot().preedit.is_empty() {
        assert!(session.command(Command::Backspace).handled);
    }
    type_text(&mut session, "nihao");
    assert_eq!(
        select_word(&mut session, "你好").commit.as_deref(),
        Some("你好")
    );
    assert_eq!(
        count(
            &fixture.main_db(),
            "SELECT count(*) FROM tbl_3_x WHERE value='西你好'"
        ),
        0
    );

    type_text(&mut session, "xi'te'le");
    select_word(&mut session, "西");
    assert!(session.command(Command::Cancel).handled);
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn a_pinned_character_inside_a_word_reconverts_its_neighbours() {
    let fixture = Fixture::new(CONVERSION_FIXTURE);
    let mut session = conversion_session(&fixture);
    session.command(Command::ConversionLeft);
    assert!(session.select(index_of(&session, "京")).handled);
    // 「背景」被拆开，「bei」单独重新转换；光标到了句末。
    assert_eq!(session.snapshot().conversion, "我去被京");
    assert_eq!(session.snapshot().conversion_focus, (4, 4));
    session.command(Command::ConversionLeft);
    session.command(Command::ConversionLeft);
    assert_eq!(session.snapshot().conversion_focus, (2, 3));
    assert!(session.select(index_of(&session, "北")).handled);
    assert_eq!(session.snapshot().conversion, "我去北京");
    assert_eq!(session.snapshot().conversion_focus, (3, 4));
    // 标点和失去焦点一样，上屏的是改好的整句。
    let finished = session.punctuation(b',');
    assert_eq!(finished.commit.as_deref(), Some("我去北京，"));
}

/// AI 回答到达时整批接在本地候选之后，本地候选一个都不挪；第一条显示在第一页最后一格是 input-runtime 的事（#6888）。
#[test]
fn an_ai_answer_goes_after_the_local_rows_without_moving_them() {
    let fixture = Fixture::new(AI_ANSWER_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni");
    let query = session.online_query().expect("a quanpin query");
    let batch = ["智一", "智二", "智三"].map(str::to_owned);
    assert!(session.apply_online_candidates(&query, &batch, CandidateSource::AiSuggestion));
    assert_eq!(
        sources(&session),
        [
            ("你".to_owned(), CandidateSource::Database),
            ("拟".to_owned(), CandidateSource::Database),
            ("妮".to_owned(), CandidateSource::Database),
            ("倪".to_owned(), CandidateSource::Database),
            ("智一".to_owned(), CandidateSource::AiSuggestion),
            ("智二".to_owned(), CandidateSource::AiSuggestion),
            ("智三".to_owned(), CandidateSource::AiSuggestion),
        ]
    );
}

#[test]
fn an_answer_of_listed_words_changes_nothing() {
    let fixture = Fixture::new(AI_ANSWER_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni");
    let query = session.online_query().expect("a quanpin query");
    assert!(session.apply_online_candidates(
        &query,
        &["妮".to_owned()],
        CandidateSource::AiSuggestion
    ));
    assert_eq!(words(&session), ["你", "拟", "妮", "倪"]);
}

#[test]
fn first_page_rows_reaches_the_dictionary_through_the_session_options() {
    // 首页行数从会话选项一路走到词库：默认 6 下 6 条精确同音词把补全词挤到首页之后，设成 8 后补全词按权重并进来。
    // 词库级测试直接调 `set_first_page_rows`，这条钉住的是 `SessionOptions` → 请求 → 引擎这段接线。
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_q(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
         INSERT INTO tbl_2_q VALUES('qi''shi','qs','其实',500);\
         INSERT INTO tbl_2_q VALUES('qi''shi','qs','歧视',400);\
         INSERT INTO tbl_2_q VALUES('qi''shi','qs','岂是',300);\
         INSERT INTO tbl_2_q VALUES('qi''shi','qs','气势',200);\
         INSERT INTO tbl_2_q VALUES('qi''shi','qs','启示',100);\
         INSERT INTO tbl_2_q VALUES('qi''shi','qs','骑士',90);\
         CREATE TABLE tbl_5_q(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
         INSERT INTO tbl_5_q VALUES('qi''shi''ye''dan''wei','qsydw','企事业单位',600);",
    );
    let mut narrow = fixture.session();
    type_text(&mut narrow, "qishi");
    let first_page = &words(&narrow)[..DEFAULT_FIRST_PAGE_ROWS];
    assert_eq!(
        first_page,
        ["其实", "歧视", "岂是", "气势", "启示", "骑士"],
        "每页 6 行时补全词占进了首页: {:?}",
        words(&narrow)
    );

    let mut wide = fixture.session_with(|options| options.first_page_rows = 8);
    type_text(&mut wide, "qishi");
    assert_eq!(
        index_of(&wide, "企事业单位"),
        1,
        "每页 8 行时补全词应按权重并入: {:?}",
        words(&wide)
    );
}

#[test]
fn a_zero_first_page_rows_reads_as_one_row() {
    // `QueryRequest` 派生 `Default`，裸 `usize` 会默认成 0，而 0 会让 `exact_rows < 首页行数` 永远不成立，
    // 与全键盘「0 当 1」的做法相反。归一只在 `FirstPageRows::new` 做一次，两个键盘都从这里过。
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_q(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
         INSERT INTO tbl_2_q VALUES('qi''shi''yuan','qsy','歧视源',100);\
         CREATE TABLE tbl_5_q(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
         INSERT INTO tbl_5_q VALUES('qi''shi''ye''dan''wei','qsydw','企事业单位',600);",
    );
    let mut zero = fixture.session_with(|options| options.first_page_rows = 0);
    type_text(&mut zero, "qishi");
    let mut one = fixture.session_with(|options| options.first_page_rows = 1);
    type_text(&mut one, "qishi");
    assert_eq!(words(&zero), words(&one), "首页行数 0 没有按 1 处理");
    assert_eq!(
        index_of(&one, "企事业单位"),
        0,
        "精确同音词一行都没有时补全词应按权重排在最前: {:?}",
        words(&one)
    );
}
