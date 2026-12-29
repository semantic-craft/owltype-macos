use super::*;

#[test]
fn ziranma_shouyou_complete_phrases_keep_the_plain_reading_and_commit_once() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_3_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_3_s VALUES('shu''ru''fa','srf','输入法',100);\
         CREATE TABLE tbl_2_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_s VALUES('shu''shen','ss','舒谌',100000);\
         CREATE TABLE tbl_4_k(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_4_k VALUES('kao''shi''fen''shu','ksfs','考试分数',100);\
         CREATE TABLE tbl_3_k(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_3_k VALUES('kao''shi''fu','ksf','靠势浮',100000);\
         CREATE TABLE tbl_5_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_5_n VALUES('ni''xi''huan''wo''ma','nxhwm','你喜欢我吗',100);\
         CREATE TABLE tbl_4_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_4_n VALUES('ni''chang''wo''ma','ncwm','怩偿我吗',100000);",
    );
    let codes = Arc::new(
        crate::helpcode::HelpcodeKeymap::from_table_bytes("偿=rs\n法=ut\n分=pp\n浮=up\n欢=vp\n靠=ph\n考=tv\n吗=kv\n你=rp\n入=pd\n势=fp\n试=ah\n输=hr\n舒=rv\n数=dp\n我=pd\n喜=tk\n谌=ac\n怩=xv\n".as_bytes())
        .unwrap(),
    );
    // 使用随产品分发的真实码表；这两个首码正好让三音节输入与两音节直接辅助码重叠。
    assert!(codes.code("舒").unwrap().starts_with('r'));
    assert!(codes.code("谌").unwrap().starts_with('a'));
    let profile = crate::shuangpin::profile::profile(ShuangpinProfileKind::Ziranma).unwrap();
    for enabled in [true, false] {
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_profile = ShuangpinProfileKind::Ziranma;
            options.helpcode = enabled;
            options.helpcode_table = Some(codes.clone());
            options.shuangpin_helpcode_modes.direct_helpcode = true;
            options.fuzzy_pinyin.rules = 0;
        });
        for _ in 0..2 {
            for (reading, expected) in [
                ("shu'ru'fa", "输入法"),
                ("kao'shi'fen'shu", "考试分数"),
                ("ni'xi'huan'wo'ma", "你喜欢我吗"),
            ] {
                let typed = crate::shuangpin::utils::encode_pinyin(reading, profile)
                    .unwrap()
                    .replace('\'', "");
                for byte in typed.bytes() {
                    let result = session.character(byte, false);
                    assert!(
                        result.handled && result.commit.is_none(),
                        "{typed}: {result:?}"
                    );
                }
                assert_eq!(session.snapshot().editing_text, typed);
                assert_eq!(words(&session)[0], expected, "enabled={enabled}: {typed}");
                if enabled && expected == "输入法" {
                    assert!(index_of(&session, expected) < index_of(&session, "舒谌"));
                }
                assert_eq!(session.finish(0).commit.as_deref(), Some(expected));
                assert!(session.snapshot().editing_text.is_empty());
            }
        }
        if enabled {
            type_text(&mut session, "uurufa");
            let direct = index_of(&session, "舒谌");
            assert_eq!(session.select(direct).commit.as_deref(), Some("舒谌"));
            assert!(session.snapshot().editing_text.is_empty());
        }
    }
}

#[test]
fn ignored_scheme_key_does_not_clone_preedit_for_change_detection() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni'");

    let (result, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.input.handle_character(b'\'', false)
    });

    assert!(!result.handled);
    // 候选行字段是 `SharedString`：克隆行只加引用计数，新建行的每个非空字段多一个 `Arc`。
    assert_eq!(allocations, 19);
}

/// Turning mixed input off ends the tail with it: switched back on, the same letters are a wubi code again.
#[test]
fn switching_mixed_input_off_ends_the_tail() {
    let fixture = Fixture::new(WUBI_TAIL_FIXTURE);
    let mut session = wubi_pinyin_tail(&fixture);
    session.set_wubi_mixed_pinyin(false);
    session.set_wubi_mixed_pinyin(true);
    assert_eq!(
        schemes(&session).first(),
        Some(&("人".to_owned(), SchemeType::Wubi))
    );
}

#[test]
fn the_pause_is_measured_from_the_last_commit() {
    let fixture = Fixture::new(CONTEXT_FIXTURE);
    let mut session = fixture.session();
    let clock = TestClock::install(&mut session);
    type_text(&mut session, "ni");
    select_word(&mut session, "甲");
    clock.advance(Duration::from_secs(8));
    type_text(&mut session, "hao");
    assert!(
        session.input.chain.previous.is_some(),
        "eight seconds is not yet a pause"
    );
    session.command(Command::Cancel);
    clock.advance(Duration::from_millis(1));
    type_text(&mut session, "hao");
    assert!(session.input.chain.previous.is_none());
}

#[test]
fn nihao_selection_and_commit() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.raw_segmentation, "ni'hao");
    assert_eq!(words(&session)[..2], ["你好".to_owned(), "拟好".to_owned()]);
    assert!(!session.select(99).handled);
    assert_eq!(session.select(1).commit.as_deref(), Some("拟好"));
    assert!(session.snapshot().preedit.is_empty());

    type_text(&mut session, "nihao");
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("你好")
    );
    type_text(&mut session, "nihao");
    assert_eq!(session.punctuation(b',').commit.as_deref(), Some("你好，"));
    type_text(&mut session, "nihao");
    assert_eq!(session.candidate_key(b'2').commit.as_deref(), Some("拟好"));
}

#[test]
fn edge_selection_commits_one_han_character() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    for (word, first, last) in [
        ("拟好", "拟", "好"),
        ("𠀀方案𠮷", "𠀀", "𠮷"),
        ("C语言 2", "语", "言"),
    ] {
        type_text(&mut session, "nihao");
        let index = index_of(&session, word);
        let result = session.select_edge(index, CandidateEdge::FirstHan);
        assert_eq!(result.commit.as_deref(), Some(first));
        assert!(session.snapshot().preedit.is_empty());
        type_text(&mut session, "nihao");
        let result = session.select_edge(index, CandidateEdge::LastHan);
        assert_eq!(result.commit.as_deref(), Some(last));
    }
    type_text(&mut session, "nihao");
    let github = index_of(&session, "GitHub");
    assert!(!session.select_edge(github, CandidateEdge::FirstHan).handled);
    assert_eq!(session.snapshot().preedit, "nihao");
}

#[test]
fn backspace_commit_raw_cancel_and_scheme_switch() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "niha");
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("niha")
    );
    type_text(&mut session, "nihao");
    let cancelled = session.command(Command::Cancel);
    assert!(cancelled.handled && cancelled.commit.is_none());
    assert!(session.snapshot().preedit.is_empty());
    type_text(&mut session, "nihao");
    session.switch_scheme(SchemeType::Shuangpin).unwrap();
    assert!(session.snapshot().preedit.is_empty());
    assert_eq!(session.snapshot().scheme, SchemeType::Shuangpin);
}

#[test]
fn idle_keys_pass_through() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    assert!(!session.character(b'1', false).handled);
    assert!(!session.command(Command::Backspace).handled);
    assert!(!session.command(Command::CommitRaw).handled);
    assert!(!session.select(0).handled);
    assert!(!session.character(b'\'', false).handled);
    assert!(!session.character(b'N', false).handled);
    assert!(!session.candidate_key(b'1').handled);
}

#[test]
fn an_edit_rejects_the_answer_to_the_old_composition() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni");
    let query = session.online_query().expect("a quanpin query");
    assert_eq!(query.query_text, "ni");
    assert_eq!(query.identity, "0:ni");
    assert_eq!(query.identity.capacity(), query.identity.len());
    assert!(query.cloud_eligible && query.ai_eligible);
    session.command(Command::MoveHome);
    session.command(Command::DeleteForward);
    session.character(b'n', false);
    session.command(Command::MoveEnd);
    assert_eq!(session.snapshot().editing_text, "ni");
    assert!(!session.apply_online_candidate(&query, "旧响应", CandidateSource::CloudSuggestion));
    let live = session.online_query().expect("a quanpin query");
    assert!(session.apply_online_candidate(&live, "妮", CandidateSource::CloudSuggestion));
    assert!(words(&session).contains(&"妮".to_owned()));
}

/// test_input_session.cpp (longer phrases): a row that continues past the typed syllables keeps the typed reading as its pinyin, and selecting it commits the whole phrase and ends the composition.
#[test]
fn selecting_a_longer_phrase_commits_it_whole() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',8000),('ni','n','泥',7000);\
CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',10000),('ni''hao','nh','拟好',30);\
CREATE TABLE tbl_3_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_3_n VALUES('ni''hao''ma','nhm','你好吗',900);",
    );
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    let index = index_of(&session, "你好吗");
    let row = &session.snapshot().candidates[index];
    assert_eq!(row.pinyin, "ni'hao");
    assert_eq!(row.canonical_pinyin, "ni'hao'ma");
    let result = session.select(index);
    assert!(result.handled);
    assert_eq!(result.commit.as_deref(), Some("你好吗"));
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn an_unmatched_date_keyword_commits_as_typed() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    TestClock::install(&mut session);
    assert!(session.character(b'T', true).handled);
    type_text(&mut session, "xin");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "Txin");
    assert_eq!(snapshot.candidates.len(), 1);
    assert_eq!(snapshot.candidates[0].pinyin, "Txin");
    assert_eq!(snapshot.candidates[0].source, CandidateSource::Fallback);
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("Txin")
    );
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);

    session.character(b'T', true);
    type_text(&mut session, "rq");
    let dates = words(&session);
    assert_eq!(dates.first().map(String::as_str), Some("2026年8月9日"));
}

#[test]
fn slash_after_a_composition_is_still_the_typed_character() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    type_text(&mut session, "ni");
    assert!(!session.snapshot().spelling_symbols.contains('/'));
    assert!(!session.character(b'/', false).handled);
    // A runtime finishes the composition before it asks for the mark, so the session is empty by the time the mark is translated; it must not open the mode then.
    let finished = session.finish(0);
    assert_eq!(finished.commit.as_deref(), Some("你"));
    assert!(!session.punctuation(b'/').handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
}

#[test]
fn choosing_a_word_pins_it_and_commits_the_sentence() {
    let fixture = Fixture::new(CONVERSION_FIXTURE);
    let mut session = conversion_session(&fixture);
    session.command(Command::ConversionLeft);
    session.command(Command::ConversionLeft);
    let picked = session.select(index_of(&session, "北京"));
    assert!(picked.handled && picked.commit.is_none(), "{picked:?}");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.conversion, "我去北京");
    // 选完光标移到这段后面，正好是句末。
    assert_eq!(snapshot.conversion_focus, (4, 4));

    // 回车上屏改好的汉字，不是拼音。
    let committed = session.command(Command::CommitRaw);
    assert_eq!(committed.commit.as_deref(), Some("我去北京"));
    assert_eq!(committed.diagnostic, None);
    assert!(session.snapshot().preedit.is_empty());
    // 改好的整句与选中整句候选一样存成个人词条。
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT count(*) FROM user_dictionary_operations WHERE key='wo''qu''bei''jing' AND value='我去北京' AND user_inserted=1"
        ),
        1
    );
}

#[test]
fn the_conversion_starts_from_the_highlighted_row() {
    let fixture = Fixture::new(CONVERSION_FIXTURE);
    let mut session = conversion_session(&fixture);
    // 另一条整句排在第二位（宿主高亮着它，比如 runtime 把它重排到了前面）。
    let mut second = session.input.mixed_candidates[0].clone();
    second.word = "我去北京".into();
    second.sentence_words = vec!["我".into(), "去".into(), "北京".into()];
    session.input.mixed_candidates.insert(1, second);
    assert!(session.conversion_left_from(1).handled);
    assert_eq!(session.snapshot().conversion, "我去北京");
    assert_eq!(session.snapshot().conversion_focus, (3, 4));
    // 已在改字里时与普通的左移相同，不再换行。
    session.conversion_left_from(0);
    assert_eq!(session.snapshot().conversion, "我去北京");
    assert_eq!(session.snapshot().conversion_focus, (2, 4));
    // 什么都没改就上屏时，上屏的是进入改字时的那一行。
    session.command(Command::Cancel);
    session.conversion_left_from(1);
    for _ in 0..4 {
        session.command(Command::ConversionRight);
    }
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("我去北京")
    );

    // 高亮的不是覆盖整个组字的句子时进不了改字，按字母光标左移。
    type_text(&mut session, "woqubeijing");
    let prefix = index_of(&session, "我");
    assert!(session.conversion_left_from(prefix).handled);
    assert!(session.snapshot().conversion.is_empty());
    assert_eq!(session.snapshot().caret_position, 10);
}

/// 中文标点样式作用于走中文标点表的方案；日语有自己独立的标点表，不在这里（见 `japanese_scheme_commits_japanese_punctuation`）。
#[test]
fn punctuation_marks_follow_every_scheme_with_chinese_punctuation() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut japanese = fixture.session_with(|options| options.punctuation_marks = CORNER_HOLLOW);
    japanese.switch_scheme(SchemeType::JapaneseRomaji).unwrap();
    // 弯引号键没有日文映射，交回宿主原样打出；方括号键走日文表的 「」，不受空心括号样式影响。
    assert!(japanese.punctuation(b'\'').commit.is_none());
    assert_eq!(japanese.punctuation(b']').commit.as_deref(), Some("」"));

    let mut cantonese = fixture.session_with(|options| {
        options.punctuation_marks = CORNER_HOLLOW;
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese_dictionary(fixture.path());
    });
    // 粤拼空闲时 `'` 是标点，不是音节分隔。
    assert_eq!(cantonese.punctuation(b'\'').commit.as_deref(), Some("「"));
    assert_eq!(cantonese.punctuation(b'"').commit.as_deref(), Some("『"));

    // 韩文写半角 ASCII，样式不起作用。
    let mut korean = fixture.session_with(|options| {
        options.punctuation_marks = CORNER_HOLLOW;
        options.scheme = SchemeType::Korean;
    });
    for mark in *b"'\"[]" {
        let idle = korean.punctuation(mark);
        assert!(!idle.handled && idle.commit.is_none());
    }
}

#[test]
fn set_punctuation_marks_applies_live_without_resetting_alternation() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    assert_eq!(session.punctuation(b'"').commit.as_deref(), Some("“"));
    session.set_punctuation_marks(CORNER_HOLLOW);
    assert_eq!(session.punctuation(b'"').commit.as_deref(), Some("』"));
    assert_eq!(session.punctuation(b'[').commit.as_deref(), Some("〖"));
    session.set_punctuation_marks(crate::punctuation::PunctuationMarks::default());
    assert_eq!(session.punctuation(b'"').commit.as_deref(), Some("“"));
    assert_eq!(session.punctuation(b'[').commit.as_deref(), Some("【"));
}

#[test]
fn idle_backspace_undoes_a_deleted_quote_but_not_an_older_one() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    assert_eq!(session.punctuation(b'"').commit.as_deref(), Some("“"));
    assert!(!session.command(Command::Backspace).handled);
    assert_eq!(session.punctuation(b'"').commit.as_deref(), Some("“"));

    assert_eq!(session.punctuation(b':').commit.as_deref(), Some("："));
    assert!(!session.command(Command::Backspace).handled);
    assert_eq!(session.punctuation(b'"').commit.as_deref(), Some("”"));
}
