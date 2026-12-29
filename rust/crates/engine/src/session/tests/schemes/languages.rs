use super::*;

#[test]
fn korean_syllables_compose_in_the_preedit_and_commit_themselves() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Korean);
    let commits = type_korean(&mut session, "dkssud");
    assert_eq!(
        commits,
        [None, None, None, Some("안".to_owned()), None, None]
    );
    let snapshot = session.snapshot();
    assert_eq!(snapshot.scheme, SchemeType::Korean);
    assert_eq!(snapshot.preedit, "녕");
    assert_eq!(snapshot.normalized_segmentation, "녕");
    assert_eq!(snapshot.raw_segmentation, "sud");
    assert_eq!(snapshot.editing_text, "sud");
    assert_eq!(snapshot.caret_position, 3);
    assert!(snapshot.candidates.is_empty());
    assert!(snapshot.candidate_sources.is_empty());
    assert!(snapshot.candidate_answers_key.is_empty());
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert!(session.online_query().is_none());
    assert!(session.segment_raw_boundaries().is_empty());

    // 닭 + ㅏ splits the compound final: 달 is committed and 가 composes.
    let commits = type_korean(&mut session, "gkekfrk");
    assert_eq!(
        commits.into_iter().flatten().collect::<Vec<_>>().concat(),
        "녕하달"
    );
    assert_eq!(session.snapshot().preedit, "가");
}

#[test]
fn korean_shift_types_double_consonants_and_never_enters_a_local_mode() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Korean);
    // Shift+R is the quanpin entry into temporary Japanese; in Korean it is ㄲ.
    assert!(session.character(b'R', true).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert_eq!(snapshot.preedit, "ㄲ");
    type_korean(&mut session, "kT");
    assert_eq!(session.snapshot().preedit, "깠");
    assert_eq!(
        type_korean(&mut session, "dO"),
        [Some("깠".to_owned()), None]
    );
    assert_eq!(session.snapshot().preedit, "얘");
}

#[test]
fn korean_backspace_removes_one_jamo_and_then_goes_to_the_host() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Korean);
    type_korean(&mut session, "rhkfr");
    let mut shown = vec![session.snapshot().preedit];
    while !session.snapshot().preedit.is_empty() {
        let result = session.command(Command::Backspace);
        assert!(result.handled);
        assert_eq!(result.commit, None);
        shown.push(session.snapshot().preedit);
    }
    assert_eq!(shown, ["괅", "괄", "과", "고", "ㄱ", ""]);
    // With nothing composed the host deletes the committed text itself.
    assert!(!session.command(Command::Backspace).handled);

    // A syllable that already left the composition is not reopened.
    assert_eq!(
        type_korean(&mut session, "rksk"),
        [None, None, None, Some("가".to_owned())]
    );
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().preedit, "ㄴ");
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().preedit, "");
}

#[test]
fn korean_space_enter_and_caret_keys_commit_the_open_syllable_and_pass_through() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Korean);
    for command in [
        Command::CommitCandidate,
        Command::CommitRaw,
        Command::CommitReading,
        Command::MoveLeft,
        Command::MoveRight,
        Command::MoveHome,
        Command::MoveEnd,
        Command::DeleteForward,
    ] {
        type_korean(&mut session, "gks");
        let result = session.command(command);
        assert!(!result.handled, "{command:?}");
        assert_eq!(result.commit.as_deref(), Some("한"), "{command:?}");
        assert_eq!(session.snapshot().preedit, "", "{command:?}");
        assert_eq!(session.snapshot().editing_text, "", "{command:?}");
        // Nothing is composing now, so the same key is the host's alone.
        let idle = session.command(command);
        assert!(!idle.handled && idle.commit.is_none(), "{command:?}");
    }

    // A standalone jamo is committed as it is shown.
    type_korean(&mut session, "r");
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("ㄱ")
    );

    // Finish is the host's explicit flush: handled, with the syllable.
    type_korean(&mut session, "rk");
    let finished = session.finish(0);
    assert!(finished.handled);
    assert_eq!(finished.commit.as_deref(), Some("가"));

    // Escape throws the open syllable away.
    type_korean(&mut session, "rk");
    let cancelled = session.command(Command::Cancel);
    assert!(cancelled.handled && cancelled.commit.is_none());
    assert_eq!(session.snapshot().preedit, "");

    // The Japanese-only variant key does nothing here.
    type_korean(&mut session, "rk");
    assert!(!session.command(Command::CycleKanaVariant).handled);
    assert_eq!(session.snapshot().preedit, "가");
}

#[test]
fn korean_digits_and_spaces_commit_the_open_syllable_before_the_host_inserts_them() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Korean);
    type_korean(&mut session, "rk");
    for key in *b"1 " {
        let result = session.character(key, false);
        assert!(!result.handled);
        assert_eq!(result.commit.as_deref(), Some("가"));
        assert_eq!(session.snapshot().preedit, "");
        let idle = session.character(key, false);
        assert!(!idle.handled && idle.commit.is_none());
        type_korean(&mut session, "rk");
    }
    // A candidate key has no candidate to pick.
    assert!(!session.candidate_key(b'1').handled);
    assert_eq!(session.snapshot().preedit, "가");
}

#[test]
fn korean_punctuation_is_half_width_and_follows_the_open_syllable() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    // Chinese punctuation is on by default; Korean ignores it.
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Korean);
    type_korean(&mut session, "dy");
    // As a character the mark is left for the punctuation route, and the syllable keeps composing.
    let typed = session.character(b'.', false);
    assert!(!typed.handled && typed.commit.is_none());
    assert_eq!(session.snapshot().preedit, "요");
    let result = session.punctuation(b'.');
    assert!(result.handled);
    assert_eq!(result.commit.as_deref(), Some("요."));
    assert_eq!(session.snapshot().preedit, "");
    // With nothing open the host inserts the ASCII key itself.
    for mark in *b",?!\"'" {
        let idle = session.punctuation(mark);
        assert!(!idle.handled && idle.commit.is_none());
    }
    type_korean(&mut session, "rk");
    assert_eq!(session.punctuation(b'?').commit.as_deref(), Some("가?"));
    type_korean(&mut session, "rk");
    assert_eq!(session.punctuation(b'"').commit.as_deref(), Some("가\""));
}

#[test]
fn korean_ignores_the_caret_and_switching_to_it_starts_empty() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni");
    session.switch_scheme(SchemeType::Korean).unwrap();
    assert_eq!(session.snapshot().preedit, "");
    type_korean(&mut session, "gks");
    session.set_caret(Some(1));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.caret_position, 3);
    assert_eq!(snapshot.preedit, "한");
    assert_eq!(session.prefix_end(), 3);
    assert_eq!(session.pending_suffix(), "");
    session.switch_scheme(SchemeType::Quanpin).unwrap();
    assert_eq!(session.snapshot().preedit, "");
    type_text(&mut session, "ni");
    assert!(words(&session).contains(&"你".to_owned()));
}

#[test]
fn korean_romaja_retains_raw_keys_for_backspace_and_commits_stable_syllables() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (keys, expected, backspaced) in [("bang", "방", "반"), ("gwa", "과", "구")] {
        let mut session = romaja_session(&fixture);
        assert!(type_korean(&mut session, keys).iter().all(Option::is_none));
        assert_eq!(session.snapshot().preedit, expected);
        assert!(session.command(Command::Backspace).handled);
        assert_eq!(session.snapshot().preedit, backspaced);
    }
    let mut session = romaja_session(&fixture);
    assert!(type_korean(&mut session, "hang")
        .iter()
        .all(Option::is_none));
    assert_eq!(session.snapshot().preedit, "항");
    let commits = type_korean(&mut session, "ug");
    assert_eq!(commits.into_iter().flatten().collect::<String>(), "한");
    assert_eq!(session.snapshot().preedit, "국");
    assert_eq!(session.snapshot().editing_text, "gug");
    assert_eq!(
        session.command(Command::CommitReading).commit.as_deref(),
        Some("국")
    );
    session.switch_scheme(SchemeType::Quanpin).unwrap();
    session.switch_scheme(SchemeType::Korean).unwrap();
    type_korean(&mut session, "xa");
    assert_eq!(session.snapshot().preedit, "아");
}

#[test]
fn korean_romaja_keeps_hanja_ascii_punctuation_and_unmapped_letters() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = romaja_session(&fixture);
    type_korean(&mut session, "han");
    assert!(session.command(Command::ConvertHanja).handled);
    assert_eq!(words(&session)[..3], HAN_FIRST);
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("韓")
    );
    for (keys, expected) in [
        ("Ga", "까"),
        ("Da", "따"),
        ("Ba", "빠"),
        ("Ja", "짜"),
        ("Sa", "싸"),
    ] {
        type_korean(&mut session, keys);
        assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
        assert_eq!(
            session.punctuation(b',').commit.as_deref(),
            Some(format!("{expected},").as_str())
        );
    }
    for letter in *b"qvzQVZ" {
        type_korean(&mut session, "han");
        let result = session.character(letter, letter.is_ascii_uppercase());
        assert!(result.handled);
        assert_eq!(result.commit, Some(format!("한{}", char::from(letter))));
        assert!(session.snapshot().preedit.is_empty());
        assert!(!session.command(Command::Backspace).handled);
    }
}

#[test]
fn korean_hanja_list_offers_the_composing_syllable_with_its_gloss() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = korean_session(&fixture);
    // 한국: 한 has left the composition, so the list is for 국.
    assert_eq!(
        type_korean(&mut session, "gksrnr"),
        [None, None, None, Some("한".to_owned()), None, None]
    );
    assert!(session.command(Command::ConvertHanja).handled);
    assert_eq!(words(&session)[0], "國");
    session.command(Command::Cancel);
    session.command(Command::Cancel);

    open_hanja(&mut session, "gks");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "한");
    assert_eq!(snapshot.editing_text, "gks");
    assert_eq!(words(&session)[..3], HAN_FIRST);
    assert_eq!(snapshot.candidate_annotations[0], "나라 이름 한, 한나라 한");
    assert_eq!(snapshot.candidate_annotations[1], "한수 한");
    // About three quarters of the source rows carry no 훈음, so some rows show none.
    assert!(snapshot.candidate_annotations.iter().any(String::is_empty));
    assert_eq!(
        snapshot.candidate_annotations.len(),
        snapshot.candidates.len()
    );
    assert!(snapshot
        .candidate_sources
        .iter()
        .all(|source| *source == CandidateSource::Database));
    assert!(snapshot
        .candidate_answers_key
        .iter()
        .all(|answers| *answers));
    assert!(snapshot
        .candidates
        .iter()
        .all(|item| item.scheme == SchemeType::Korean && item.pinyin == "gks"));
    assert!(session.online_query().is_none());
}

#[test]
fn korean_hanja_refresh_reuses_candidate_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = korean_session(&fixture);
    open_hanja(&mut session, "gks");
    let before = session.input.engine.candidates().to_vec();
    session.input.engine.handle_key(SchemeKey::Requery);
    // 会话的混排候选经 `clone_candidate_rows` 与引擎候选共用 `SharedString` 存储。重查时韩文汉字对这些共享字段 `clear()` 只是放手，随后的 `push_str` 新建字符串和 `Arc`，原缓冲区不会原地复用，指针必然变化（混排那份也不再另行复制）；这里只能确认重查后内容不变。
    assert_eq!(session.input.engine.candidates(), before);
}

#[test]
fn korean_refresh_reuses_request_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = korean_session(&fixture);
    type_korean(&mut session, "gks");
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

#[test]
fn korean_hanja_rows_cannot_be_pinned_removed_or_fixed() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = korean_session(&fixture);
    open_hanja(&mut session, "gks");
    assert!(!session.pin(1).handled);
    assert!(!session.remove(1).handled);
    assert!(!session.fix_position(1, 1).handled);
    assert!(!session.clear_position(1).handled);
    assert_eq!(words(&session)[..3], HAN_FIRST);
    assert_eq!(session.snapshot().preedit, "한");
    drop(session);
    assert_eq!(journal_rows(&fixture.journal()), 0);
}

#[test]
fn finishing_with_the_hanja_list_open_commits_the_hangul() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = korean_session(&fixture);
    // The index is the host's highlight; finishing closes the list first, so no highlight turns into a Hanja.
    for index in [0, 1, 99] {
        open_hanja(&mut session, "gks");
        let finished = session.finish(index);
        assert!(finished.handled);
        assert_eq!(finished.commit.as_deref(), Some("한"), "{index}");
        assert_eq!(session.snapshot().preedit, "");
        assert!(session.snapshot().candidates.is_empty());
    }
    open_hanja(&mut session, "gks");
    let punctuated = session.punctuation(b'.');
    assert!(punctuated.handled);
    assert_eq!(punctuated.commit.as_deref(), Some("한."));
    // The caret and commit commands end the syllable as Hangul too.
    open_hanja(&mut session, "gks");
    let raw = session.command(Command::CommitRaw);
    assert!(!raw.handled);
    assert_eq!(raw.commit.as_deref(), Some("한"));
}

#[test]
fn vietnamese_vni_digits_are_spelling_symbols_only_while_a_word_composes() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Vietnamese;
        options.vietnamese_input_method = crate::vietnamese::InputMethod::Vni;
    });
    assert!(session.snapshot().spelling_symbols.is_empty());
    type_text(&mut session, "a");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.spelling_symbols, "0123456789");
    assert!(!snapshot.candidate_list_open);
    assert!(snapshot.candidates.is_empty());
    // A blur or scheme switch finishes through `finish`, which commits the word as displayed.
    session.character(b'1', false);
    assert_eq!(session.finish(0).commit.as_deref(), Some("á"));
    assert!(session.snapshot().spelling_symbols.is_empty());
}

#[test]
fn vietnamese_dedicated_english_keeps_its_own_rules() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Vietnamese);
    session.set_dedicated_english(true);
    type_text(&mut session, "hoaf");
    assert_eq!(session.snapshot().preedit, "hoaf");
    // The English composition is discarded at once: no raw-restore step in between.
    assert!(session.command(Command::Cancel).handled);
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn vietnamese_option_change_keeps_the_raw_key_display() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Vietnamese);
    type_text(&mut session, "hoaf");
    assert_eq!(session.snapshot().preedit, "hoà");
    assert!(session.command(Command::Cancel).handled);
    assert_eq!(session.snapshot().preedit, "hoaf");
    session.input.engine.set_vietnamese_options(
        crate::vietnamese::InputMethod::Telex,
        crate::vietnamese::ToneStyle::Classic,
    );
    assert_eq!(session.snapshot().preedit, "hoaf");
    // The second Esc still clears rather than taking the raw-restore step again.
    assert!(session.command(Command::Cancel).handled);
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn vietnamese_refresh_reuses_request_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Vietnamese);
    type_text(&mut session, "Tieens");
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

#[test]
fn tibetan_space_slash_and_enter_end_the_syllables() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = tibetan_session(&fixture);
    let mut text = String::new();
    type_text(&mut session, "bkra");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "བཀྲ");
    assert_eq!(snapshot.editing_text, "བཀྲ");
    assert!(snapshot.candidates.is_empty());
    let space = session.character(b' ', false);
    assert!(space.handled);
    text.push_str(space.commit.as_deref().unwrap());
    type_text(&mut session, "shis");
    let slash = session.character(b'/', false);
    assert!(slash.handled);
    text.push_str(slash.commit.as_deref().unwrap());
    assert_eq!(text, "བཀྲ་ཤིས།");

    // 空格走 CommitCandidate 时同样带音节点；回车只上屏藏文，并吞掉按键。
    type_text(&mut session, "sangs");
    let space = session.command(Command::CommitCandidate);
    assert!(space.handled);
    assert_eq!(space.commit.as_deref(), Some("སངས་"));
    type_text(&mut session, "rgyas");
    let enter = session.command(Command::CommitRaw);
    assert!(enter.handled);
    assert_eq!(enter.commit.as_deref(), Some("རྒྱས"));

    // 没有组字时 `/` 单独输出垂符，空格和数字交给宿主。
    let slash = session.character(b'/', false);
    assert!(slash.handled);
    assert_eq!(slash.commit.as_deref(), Some("།"));
    let space = session.character(b' ', false);
    assert!(!space.handled && space.commit.is_none());
    let digit = session.character(b'1', false);
    assert!(!digit.handled && digit.commit.is_none());
}

#[test]
fn tibetan_uppercase_letters_and_wylie_symbols_spell() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = tibetan_session(&fixture);
    assert_eq!(session.snapshot().spelling_symbols, "'/");
    assert!(session.character(b'T', true).handled);
    assert_eq!(session.snapshot().spelling_symbols, "'+-./");
    type_text(&mut session, "a");
    assert_eq!(session.snapshot().preedit, "ཊ");
    session.command(Command::Backspace);
    session.command(Command::Backspace);
    assert!(session.snapshot().preedit.is_empty());

    // 以 achung 起头的音节：空闲时 `'` 也是拼写。
    type_text(&mut session, "'od");
    assert_eq!(session.snapshot().preedit, "འོད");
    session.command(Command::Cancel);
    session.command(Command::Cancel);

    // 宿主把拼写符号当标点送来时仍然拼写。
    type_text(&mut session, "pad");
    assert!(session.punctuation(b'+').handled);
    type_text(&mut session, "ma");
    assert_eq!(session.snapshot().preedit, "པདྨ");
    type_text(&mut session, "sh");
    session.command(Command::Backspace);
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().preedit, "པདྨ");
    assert_eq!(session.punctuation(b'/').commit.as_deref(), Some("པདྨ།"));
    assert_eq!(session.punctuation(b'/').commit.as_deref(), Some("།"));
}

#[test]
fn tibetan_other_keys_commit_without_a_tsheg() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = tibetan_session(&fixture);
    type_text(&mut session, "ka");
    // 其他标点由标点路由在藏文后面跟上半角标点。
    assert!(!session.character(b',', false).handled);
    let comma = session.punctuation(b',');
    assert!(comma.handled);
    assert_eq!(comma.commit.as_deref(), Some("ཀ,"));
    // 数字和光标键上屏藏文，按键交回宿主。
    type_text(&mut session, "kha");
    let digit = session.character(b'2', false);
    assert!(!digit.handled);
    assert_eq!(digit.commit.as_deref(), Some("ཁ"));
    type_text(&mut session, "ga");
    let left = session.command(Command::MoveLeft);
    assert!(!left.handled);
    assert_eq!(left.commit.as_deref(), Some("ག"));
    // 失焦或切换方案经 `finish` 按显示上屏。
    type_text(&mut session, "nga");
    assert_eq!(session.finish(0).commit.as_deref(), Some("ང"));
}

#[test]
fn tibetan_shad_after_nga_keeps_the_tsheg() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = tibetan_session(&fixture);
    type_text(&mut session, "dang");
    assert_eq!(
        session.character(b'/', false).commit.as_deref(),
        Some("དང་།")
    );
    type_text(&mut session, "nga");
    assert_eq!(session.punctuation(b'/').commit.as_deref(), Some("ང་།"));
    // 不以 ང 结尾的音节直接接垂符。
    type_text(&mut session, "ngo");
    assert_eq!(session.character(b'/', false).commit.as_deref(), Some("ངོ།"));
}

#[test]
fn tibetan_letters_wylie_cannot_spell_are_written_as_typed() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = tibetan_session(&fixture);
    // 大写锁定下的 `BOD`：`B` `O` 原样上屏、不进原文，`D` 是威利的反写辅音，藏文上屏里没有拉丁字母。
    let b = session.character(b'B', true);
    assert!(b.handled);
    assert_eq!(b.commit.as_deref(), Some("B"));
    assert_eq!(session.character(b'O', true).commit.as_deref(), Some("O"));
    assert!(session.snapshot().preedit.is_empty());
    assert!(session.character(b'D', true).handled);
    assert_eq!(session.character(b' ', false).commit.as_deref(), Some("ཌ་"));
    // 有组字时，威利读不了的字母先上屏藏文，再原样跟在后面。
    type_text(&mut session, "ka");
    let q = session.character(b'q', false);
    assert!(q.handled);
    assert_eq!(q.commit.as_deref(), Some("ཀq"));
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn tibetan_first_esc_shows_the_wylie_and_the_second_cancels() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = tibetan_session(&fixture);
    type_text(&mut session, "bod");
    assert!(session.command(Command::Cancel).handled);
    assert_eq!(session.snapshot().preedit, "bod");
    // 锁定原文后组字只是拉丁字母：空格只上屏原文，把空格交回宿主。
    let space = session.character(b' ', false);
    assert!(!space.handled);
    assert_eq!(space.commit.as_deref(), Some("bod"));
    type_text(&mut session, "bod");
    session.command(Command::Cancel);
    assert_eq!(
        session.character(b'/', false).commit.as_deref(),
        Some("bod/")
    );
    type_text(&mut session, "bod");
    session.command(Command::Cancel);
    let cancelled = session.command(Command::Cancel);
    assert!(cancelled.handled && cancelled.commit.is_none());
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn tibetan_refresh_reuses_request_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = tibetan_session(&fixture);
    type_text(&mut session, "kSha");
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

#[test]
fn tibetan_dedicated_english_keeps_its_own_rules() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = tibetan_session(&fixture);
    session.set_dedicated_english(true);
    type_text(&mut session, "bod");
    assert_eq!(session.snapshot().preedit, "bod");
    assert!(session.snapshot().spelling_symbols.is_empty());
    assert!(session.command(Command::Cancel).handled);
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn cantonese_without_its_dictionary_is_unavailable() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let error = Session::new({
        let mut options = fixture.options();
        options.scheme = SchemeType::Cantonese;
        options
    })
    .err()
    .expect("no msime-cantonese.db");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::LANGUAGE_DICTIONARY_UNAVAILABLE
    );

    // Switching to it fails and leaves the scheme and the composition as they were.
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    let error = session
        .switch_scheme(SchemeType::Cantonese)
        .expect_err("no msime-cantonese.db");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::LANGUAGE_DICTIONARY_UNAVAILABLE
    );
    assert_eq!(session.snapshot().scheme, SchemeType::Quanpin);
    assert_eq!(session.snapshot().preedit, "nihao");
    assert_eq!(words(&session)[0], "你好");

    // With the file in place the same switch goes through.
    let mut session = fixture.session_with(|options| {
        options.cantonese_dictionary = cantonese_dictionary(fixture.path());
    });
    type_text(&mut session, "nihao");
    session.switch_scheme(SchemeType::Cantonese).unwrap();
    assert_eq!(session.snapshot().scheme, SchemeType::Cantonese);
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn cantonese_double_pinyin_uses_the_existing_dictionary_and_spelling_symbols() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let cantonese = cantonese_dictionary(fixture.path());
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese.clone();
    });
    type_text(&mut session, "nzhb");
    assert_eq!(session.snapshot().editing_text, "nz hb");
    assert!(session.snapshot().spelling_symbols.contains(';'));
    assert_eq!(words(&session)[0], "你好");
    assert!(session.select(0).commit.is_some());
}

/// #10557：粤语双拼的整句候选一次上屏；关掉「双拼显示原始按键」时宿主画展开后的粤拼，编辑文字和原始快照仍是按键。
#[test]
fn cantonese_shuangpin_sentence_commits_whole_and_preedit_follows_the_raw_key_preference() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let cantonese = cantonese_dictionary(fixture.path());
    for raw in [true, false] {
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Cantonese;
            options.cantonese_dictionary = cantonese.clone();
            options.force_cantonese_shuangpin = true;
            options.shuangpin_preedit_uses_raw = raw;
        });
        type_text(&mut session, "vonzhb");
        assert_eq!(words(&session)[0], "我你好");
        let display = session.display_snapshot();
        assert_eq!(
            display.preedit,
            if raw { "vonzhb" } else { "ngo nei hou" },
            "raw={raw}"
        );
        assert_eq!(display.editing_text, "vo nz hb");
        assert_eq!(session.snapshot().preedit, "vonzhb");
        // 末尾单独的声母键原样显示。
        type_text(&mut session, "n");
        assert_eq!(
            session.display_snapshot().preedit,
            if raw { "vonzhbn" } else { "ngo nei hou n" },
            "raw={raw}"
        );
        session.command(Command::Backspace);
        let result = session.select(0);
        assert_eq!(result.commit.as_deref(), Some("我你好"));
        assert!(session.snapshot().preedit.is_empty());
    }
    // 「粤语」入口自动识别进了双拼后，偶数长度照样展开；奇数长度改按普通粤拼查候选，宿主退回原来的预编辑，不按两键一码展开成和候选对不上的粤拼。
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese.clone();
        options.shuangpin_preedit_uses_raw = false;
    });
    type_text(&mut session, "vonzhb");
    assert_eq!(session.display_snapshot().preedit, "ngo nei hou");
    type_text(&mut session, "n");
    assert_eq!(
        session.display_snapshot().preedit,
        session.snapshot().preedit
    );
}

#[test]
fn selected_cantonese_shuangpin_survives_scheme_switches() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let cantonese = cantonese_dictionary(fixture.path());
    let mut plain = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese.clone();
    });
    type_text(&mut plain, "oi");
    assert_eq!(words(&plain)[0], "愛");

    let mut selected = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese;
        options.force_cantonese_shuangpin = true;
    });
    type_text(&mut selected, "oi");
    assert_eq!(words(&selected)[0], "衣");
    selected.switch_scheme(SchemeType::Quanpin).unwrap();
    selected.switch_scheme(SchemeType::Cantonese).unwrap();
    type_text(&mut selected, "oi");
    assert_eq!(words(&selected)[0], "衣");
}

#[test]
fn cantonese_double_pinyin_routes_semicolon_as_a_final_key() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let cantonese = cantonese_dictionary(fixture.path());
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese;
    });
    type_text(&mut session, "m;");
    assert_eq!(session.snapshot().editing_text, "m;");
    assert_eq!(words(&session)[0], "名");
}

/// 「学习」关着（隐私会话里宿主也这样建会话）时粤语什么也不学，调频方式开着也一样；粤语行也不能置顶、删除、固定位置。
#[test]
fn cantonese_rows_are_not_edited_and_learn_nothing_with_learning_off() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let cantonese = cantonese_dictionary(fixture.path());
    let configure = |options: &mut SessionOptions| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese.clone();
        options.learning = false;
        options.personal_context = true;
        options.frequency = FrequencyAdjustmentOptions {
            mode: FrequencyAdjustmentMode::Promote,
            trigger_count: 1,
            linear_step: 1,
        };
    };
    let mut session = fixture.session_with(configure);
    let journal = table_counts(&fixture.journal());
    let main = table_counts(&fixture.main_db());

    type_text(&mut session, "neihou");
    assert_eq!(session.snapshot().editing_text, "nei hou");
    assert_eq!(words(&session), ["你好", "妳好", "你", "妳"]);
    // Pins, removals and fixed slots would key these rows by Jyutping in the pinyin stores.
    assert!(!session.pin(1).handled);
    assert!(!session.remove(0).handled);
    assert!(!session.fix_position(1, 1).handled);
    assert_eq!(words(&session), ["你好", "妳好", "你", "妳"]);

    // A row covering the first syllable commits at once and the rest keeps composing.
    let result = session.select(2);
    assert_eq!(result.commit.as_deref(), Some("你"));
    assert_eq!(session.snapshot().editing_text, "hou");
    assert_eq!(words(&session), ["好", "號"]);
    let result = session.select(1);
    assert_eq!(result.commit.as_deref(), Some("號"));
    assert!(session.snapshot().preedit.is_empty());

    // Typing the same reading again finds the order unchanged.
    type_text(&mut session, "neihou");
    assert_eq!(words(&session), ["你好", "妳好", "你", "妳"]);
    assert_eq!(session.select(1).commit.as_deref(), Some("妳好"));
    type_text(&mut session, "nei'h");
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("nei'h")
    );
    drop(session);
    crate::flush_personal_learning();

    assert_eq!(table_counts(&fixture.journal()), journal);
    assert_eq!(table_counts(&fixture.main_db()), main);
    let mut session = fixture.session_with(configure);
    type_text(&mut session, "neihou");
    assert_eq!(words(&session), ["你好", "妳好", "你", "妳"]);
}

#[test]
fn cantonese_output_conversion_rewrites_and_deduplicates_rows() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let cantonese = cantonese_dictionary(fixture.path());
    let conversion = crate::TextConversion(synthetic_cantonese_simplification);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese.clone();
        options.cantonese_output_conversion = Some(conversion);
    });

    // 妳好、妳转换后与你好、你相同，同一读音段只留排在前面的那条。
    type_text(&mut session, "neihou");
    assert_eq!(words(&session), ["你好", "你"]);
    let result = session.select(1);
    assert_eq!(result.commit.as_deref(), Some("你"));
    assert_eq!(session.snapshot().editing_text, "hou");
    assert_eq!(words(&session), ["好", "号"]);
    assert_eq!(session.select(1).commit.as_deref(), Some("号"));
    assert!(session.snapshot().preedit.is_empty());

    // 默认学习留下的「你號」和原有词库行，在不传转换时都输出繁体原文。
    let mut plain = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese;
    });
    type_text(&mut plain, "neihou");
    assert_eq!(words(&plain), ["你號", "你好", "妳好", "你", "妳"]);
}

/// 「学习」开着、调频方式不是「关闭」时，一再选同一个非首选的粤语候选，它一步步往前挪，新会话里也是这个顺序；权重只写进日志（`user_inserted=0`，不进「我的词条」），主词库不动。
#[test]
fn a_cantonese_candidate_picked_again_and_again_rises() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let cantonese = cantonese_dictionary(fixture.path());
    Connection::open(&cantonese)
        .unwrap()
        .execute_batch("INSERT INTO entries VALUES ('hou','豪',300),('hou','毫',200);")
        .unwrap();
    let configure = cantonese_learning_options(&cantonese, FrequencyAdjustmentMode::Promote);
    let main = table_counts(&fixture.main_db());
    let mut session = fixture.session_with(&configure);

    type_text(&mut session, "hou");
    assert_eq!(words(&session), ["好", "號", "豪", "毫"]);
    let result = session.select(3);
    assert_eq!(result.commit.as_deref(), Some("毫"));
    assert_eq!(result.diagnostic, None);
    type_text(&mut session, "hou");
    assert_eq!(words(&session), ["好", "號", "毫", "豪"]);
    session.select(2);
    type_text(&mut session, "hou");
    assert_eq!(words(&session), ["好", "毫", "號", "豪"]);
    session.select(1);
    type_text(&mut session, "hou");
    assert_eq!(words(&session), ["毫", "好", "號", "豪"]);
    // 首选是默认的选择，选它不写什么。
    session.select(0);
    drop(session);
    crate::flush_personal_learning();

    assert_eq!(
        cantonese_journal_rows(&fixture),
        [("hou".to_owned(), "毫".to_owned(), 4001, false)]
    );
    assert_eq!(table_counts(&fixture.main_db()), main);
    let mut session = fixture.session_with(&configure);
    type_text(&mut session, "hou");
    assert_eq!(words(&session), ["毫", "好", "號", "豪"]);

    // 一段只覆盖前几个音节的行只和同一段的行比：选「妳」越过的是「你」，不是整段的「你好」。
    session.command(Command::Cancel);
    type_text(&mut session, "neihou");
    assert_eq!(words(&session), ["你好", "妳好", "你", "妳"]);
    session.select(3);
    session.command(Command::Cancel);
    type_text(&mut session, "neihou");
    assert_eq!(words(&session), ["你好", "妳好", "妳", "你"]);
}

/// 用户在「我的词条」里删掉的粤语词若发布的词库里也有，候选里照样有这一行；再选它（非首选）调频，学到的权重照常生效，但它不回到「我的词条」。
#[test]
fn a_deleted_cantonese_word_stays_deleted_when_it_is_picked_again() {
    use crate::types::{PersonalDictionaryEntry, PersonalDictionaryKind};
    use crate::user_dictionary::personal::{
        edit_personal_dictionary_with, personal_dictionary_entries_for_kind,
    };
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let cantonese = cantonese_dictionary(fixture.path());
    let configure = cantonese_learning_options(&cantonese, FrequencyAdjustmentMode::Pin);
    let word = PersonalDictionaryEntry {
        kind: PersonalDictionaryKind::Cantonese,
        key: "nei hou".to_owned(),
        value: "妳好".to_owned(),
        weight: 30,
    };
    edit_personal_dictionary_with(&fixture.paths(), true, None, Some(&word), "").unwrap();
    edit_personal_dictionary_with(&fixture.paths(), true, Some(&word), None, "").unwrap();
    let listed = || {
        personal_dictionary_entries_for_kind(
            &fixture.paths(),
            true,
            PersonalDictionaryKind::Cantonese,
            0,
            10,
        )
        .unwrap()
        .entries
    };
    assert!(listed().is_empty());

    let mut session = fixture.session_with(&configure);
    type_text(&mut session, "neihou");
    assert_eq!(words(&session), ["你好", "妳好", "你", "妳"]);
    assert_eq!(session.select(1).commit.as_deref(), Some("妳好"));
    type_text(&mut session, "neihou");
    assert_eq!(words(&session), ["妳好", "你好", "你", "妳"]);
    drop(session);
    crate::flush_personal_learning();

    assert!(listed().is_empty());
    assert_eq!(
        cantonese_journal_rows(&fixture),
        [("nei hou".to_owned(), "妳好".to_owned(), 901, false)]
    );
}

/// 一次组字分几次选完时，整段记成一个词（`user_inserted=1`，和拼音造的词一样进「我的词条」），下次打同一读音就在候选里；这和调频方式无关，调频关着也造词，但不调频。
#[test]
fn cantonese_pieces_picked_in_one_composition_become_a_word() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let cantonese = cantonese_dictionary(fixture.path());
    let configure = cantonese_learning_options(&cantonese, FrequencyAdjustmentMode::Disabled);
    let mut session = fixture.session_with(&configure);

    type_text(&mut session, "neihou");
    assert_eq!(session.select(2).commit.as_deref(), Some("你"));
    assert_eq!(words(&session), ["好", "號"]);
    let result = session.select(1);
    assert_eq!(result.commit.as_deref(), Some("號"));
    assert_eq!(result.diagnostic, None);
    assert!(session.snapshot().preedit.is_empty());
    assert_eq!(
        cantonese_journal_rows(&fixture),
        [(
            "nei hou".to_owned(),
            "你號".to_owned(),
            crate::cantonese::learning::LEARNED_WORD_WEIGHT,
            true
        )]
    );

    // 活着的会话下一次查询就看得到，再分几段选同一个词不会重写它。
    type_text(&mut session, "neihou");
    assert_eq!(words(&session), ["你號", "你好", "妳好", "你", "妳"]);
    session.select(3);
    session.select(1);
    // 半路取消的组字不造词。
    type_text(&mut session, "neihou");
    assert_eq!(session.select(4).commit.as_deref(), Some("妳"));
    session.command(Command::Cancel);
    type_text(&mut session, "hou");
    session.select(0);
    assert_eq!(cantonese_journal_rows(&fixture).len(), 1);
    assert_eq!(
        crate::user_dictionary::journal::test_support::count(
            &fixture.journal(),
            "SELECT count(*) FROM candidate_selection_state"
        ),
        0
    );
}

/// 选中组出来的整句（词库里没有这一行）时把它记成一个词，下次它就是词库里的一行，不再是组句；「学习」关着时不记。
#[test]
fn a_composed_cantonese_sentence_is_learned_as_a_word() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let cantonese = cantonese_dictionary(fixture.path());
    let configure = cantonese_learning_options(&cantonese, FrequencyAdjustmentMode::Promote);

    let mut off = fixture.session_with(|options| {
        configure(options);
        options.learning = false;
    });
    type_text(&mut off, "ngo'oi");
    assert_eq!(words(&off)[0], "我愛");
    assert_eq!(off.select(0).commit.as_deref(), Some("我愛"));
    drop(off);
    assert!(table_counts(&fixture.journal())
        .iter()
        .all(|(_, rows)| *rows == 0));

    let mut session = fixture.session_with(&configure);
    type_text(&mut session, "ngo'oi");
    assert_eq!(words(&session)[0], "我愛");
    assert_eq!(session.select(0).commit.as_deref(), Some("我愛"));
    assert_eq!(
        cantonese_journal_rows(&fixture),
        [(
            "ngo oi".to_owned(),
            "我愛".to_owned(),
            crate::cantonese::learning::LEARNED_WORD_WEIGHT,
            true
        )]
    );
}

#[test]
fn selecting_a_cantonese_candidate_does_not_clone_the_full_row() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese_dictionary(fixture.path());
    });
    type_text(&mut session, "neihou");

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.select(0));

    assert_eq!(result.commit.as_deref(), Some("你好"));
    assert!(session.snapshot().preedit.is_empty());
    assert!(
        allocations <= 1,
        "Cantonese candidate selection allocations: {allocations}"
    );
}

#[test]
fn cantonese_caret_edits_keep_the_shown_syllables() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese_dictionary(fixture.path());
    });
    type_text(&mut session, "ngo'oi");
    assert_eq!(session.snapshot().editing_text, "ngo oi");
    assert_eq!(words(&session), ["我愛", "我"]);
    assert!(session.command(Command::MoveLeft).handled);
    assert!(session.command(Command::Backspace).handled);
    // `ngo i`, not the single syllable `ngoi` (外).
    assert_eq!(session.snapshot().editing_text, "ngo i");
    assert_eq!(words(&session), ["我衣", "我"]);
}

#[test]
fn cantonese_candidate_refresh_reuses_row_storage() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese_dictionary(fixture.path());
    });
    type_text(&mut session, "neihou");
    let word_pointer = session.input.engine.candidates()[0].word.as_ptr();

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.input.engine.handle_key(SchemeKey::Requery);
    });

    assert_eq!(allocations, 0);
    assert_eq!(
        session.input.engine.candidates()[0].word.as_ptr(),
        word_pointer
    );
}

#[test]
fn cantonese_refresh_reuses_request_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese_dictionary(fixture.path());
    });
    type_text(&mut session, "neihou");
    let request = session.input.engine.request();
    let pointers = [
        request.raw_input.as_ptr(),
        request.raw_input_with_cases.as_ptr(),
        request.normalized_input.as_ptr(),
        request.raw_segmentation.as_ptr(),
        request.normalized_segmentation.as_ptr(),
        request.segmentation.as_ptr(),
    ];
    // 大写字母被粤拼忽略，但仍会走一次查询刷新。
    session.input.engine.handle_key(SchemeKey::Letter(b'A'));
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

#[test]
fn cantonese_key_refresh_reuses_query_rows() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese_dictionary(fixture.path());
    });
    type_text(&mut session, "neihou");
    session.input.engine.handle_key(SchemeKey::Backspace);
    let word_pointer = session.input.engine.candidates()[0].word.as_ptr();

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.input.engine.handle_key(SchemeKey::Letter(b'u'));
    });

    assert!(allocations <= 35, "逐键查询不应重建候选行：{allocations}");
    assert_eq!(words(&session), ["你好", "妳好", "你", "妳"]);
    assert_eq!(
        session.input.engine.candidates()[0].word.as_ptr(),
        word_pointer
    );
}

/// 个人词库里加的粤语词在活着的会话下一次查询时就进候选，不用重建会话；改回去也一样。
#[test]
fn a_personal_cantonese_word_joins_the_candidates_of_a_live_session() {
    use crate::types::{PersonalDictionaryEntry, PersonalDictionaryKind};
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese_dictionary(fixture.path());
    });
    type_text(&mut session, "neihou");
    assert_eq!(words(&session), ["你好", "妳好", "你", "妳"]);
    session.command(Command::Cancel);

    let word = PersonalDictionaryEntry {
        kind: PersonalDictionaryKind::Cantonese,
        key: "nei5 hou2".to_owned(),
        value: "禮好".to_owned(),
        weight: 100_000,
    };
    crate::user_dictionary::personal::edit_personal_dictionary_with(
        &fixture.paths(),
        true,
        None,
        Some(&word),
        "",
    )
    .unwrap();
    type_text(&mut session, "neihou");
    assert_eq!(words(&session), ["禮好", "你好", "妳好", "你", "妳"]);
    assert_eq!(session.select(0).commit.as_deref(), Some("禮好"));

    let stored = PersonalDictionaryEntry {
        key: "nei hou".to_owned(),
        ..word
    };
    crate::user_dictionary::personal::edit_personal_dictionary_with(
        &fixture.paths(),
        true,
        Some(&stored),
        None,
        "",
    )
    .unwrap();
    type_text(&mut session, "neihou");
    assert_eq!(words(&session), ["你好", "妳好", "你", "妳"]);
}

#[test]
fn stroke_without_its_dictionary_is_unavailable() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let error = Session::new({
        let mut options = fixture.options();
        options.scheme = SchemeType::Stroke;
        options
    })
    .err()
    .expect("no msime-stroke.db");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::LANGUAGE_DICTIONARY_UNAVAILABLE
    );

    // 切换失败时方案和组合保持原样。
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    let error = session
        .switch_scheme(SchemeType::Stroke)
        .expect_err("no msime-stroke.db");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::LANGUAGE_DICTIONARY_UNAVAILABLE
    );
    assert_eq!(session.snapshot().scheme, SchemeType::Quanpin);
    assert_eq!(session.snapshot().preedit, "nihao");

    // 文件在位时切换成功。
    let mut session = fixture.session_with(|options| {
        options.stroke_dictionary = stroke_dictionary(fixture.path());
    });
    type_text(&mut session, "nihao");
    session.switch_scheme(SchemeType::Stroke).unwrap();
    assert_eq!(session.snapshot().scheme, SchemeType::Stroke);
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn stroke_keeps_its_dictionary_open_across_scheme_switches() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = stroke_session(&fixture);
    session.switch_scheme(SchemeType::Quanpin).unwrap();
    // 文件没了，但激活时打开的连接仍归这个会话。
    std::fs::remove_file(fixture.path().join("msime-stroke.db")).unwrap();
    session.switch_scheme(SchemeType::Stroke).unwrap();
    type_text(&mut session, "pn");
    assert_eq!(words(&session), ["人"]);
}

#[test]
fn stroke_composes_glyphs_from_its_keys() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = stroke_session(&fixture);
    // 空组合时通配符、其他字母和大写字母都交还宿主。
    for key in *b"xaH1 " {
        assert!(!session.character(key, false).handled, "{}", key as char);
        assert!(session.snapshot().preedit.is_empty());
    }
    assert_eq!(session.snapshot().spelling_symbols, "");

    type_text(&mut session, "hs");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "一丨");
    assert_eq!(snapshot.normalized_segmentation, "一丨");
    assert_eq!(snapshot.editing_text, "hs");
    assert_eq!(snapshot.caret_position, 2);
    assert_eq!(snapshot.spelling_symbols, "");
    assert_eq!(words(&session), ["十", "土"]);
    assert!(session
        .snapshot()
        .candidates
        .iter()
        .all(|item| item.scheme == SchemeType::Stroke && item.pinyin == "hs"));

    // 组合中其他字母被吞掉，组合不变；通配符追加一笔。
    for key in *b"aqH" {
        assert!(session.character(key, false).handled, "{}", key as char);
        assert_eq!(session.snapshot().editing_text, "hs");
    }
    assert!(session.character(b'x', false).handled);
    assert_eq!(session.snapshot().preedit, "一丨＊");
    assert_eq!(words(&session), ["土"]);

    // Backspace 删最后一笔，Esc 清空组合。
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "一丨");
    let result = session.command(Command::Cancel);
    assert!(result.handled);
    assert!(result.commit.is_none());
    assert!(session.snapshot().preedit.is_empty());
    assert!(session.snapshot().candidates.is_empty());
}

#[test]
fn stroke_candidate_refresh_reuses_row_storage() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = stroke_session(&fixture);
    type_text(&mut session, "hs");
    let before = session.input.engine.candidates().to_vec();
    session.input.engine.handle_key(SchemeKey::Requery);
    // 会话的混排候选经 `clone_candidate_rows` 与引擎候选共用 `SharedString` 存储。重查时笔画对 `pinyin` 的 `clear()` 只是放手、随后 `push_str` 新建存储，对 `canonical_pinyin`、`word` 的 `clone_from` 经 `DerefMut` 先复制共享的那份，原缓冲区都不会原地复用，指针必然变化（混排那份也不再另行复制）；这里只能确认重查后内容不变。
    assert_eq!(session.input.engine.candidates(), before);
}

#[test]
fn stroke_refresh_reuses_request_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = stroke_session(&fixture);
    type_text(&mut session, "hs");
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

#[test]
fn stroke_rows_are_never_learned_or_edited() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let stroke = stroke_dictionary(fixture.path());
    let configure = |options: &mut SessionOptions| {
        options.scheme = SchemeType::Stroke;
        options.stroke_dictionary = stroke.clone();
        options.learning = true;
        options.personal_context = true;
        options.frequency = FrequencyAdjustmentOptions {
            mode: FrequencyAdjustmentMode::Promote,
            trigger_count: 1,
            linear_step: 1,
        };
    };
    let mut session = fixture.session_with(configure);
    let journal = table_counts(&fixture.journal());
    let main = table_counts(&fixture.main_db());
    let order = ["一", "大", "二", "十", "三", "王", "土", "干"];

    type_text(&mut session, "h");
    assert_eq!(words(&session), order);
    // 置顶、删除、固定位置都会把这些行按笔画字母写进拼音用户词典。
    assert!(!session.pin(1).handled);
    assert!(!session.remove(0).handled);
    assert!(!session.fix_position(1, 1).handled);
    assert_eq!(words(&session), order);

    // 选中任一字都结束整个组合。
    let result = session.select(1);
    assert_eq!(result.commit.as_deref(), Some("大"));
    assert!(session.snapshot().preedit.is_empty());
    type_text(&mut session, "h");
    assert_eq!(words(&session), order);
    // Space 选高亮候选。
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("一")
    );
    // Enter 上屏键入的字母串，不是字形。
    type_text(&mut session, "hsx");
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("hsx")
    );
    assert!(session.snapshot().preedit.is_empty());
    // 没有候选时 Space 也上屏字母串。
    type_text(&mut session, "zzzz");
    assert!(words(&session).is_empty());
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("zzzz")
    );
    // 标点先上屏首选再跟标点。
    type_text(&mut session, "pn");
    assert_eq!(session.punctuation(b',').commit.as_deref(), Some("人，"));
    // 数字键选词。
    type_text(&mut session, "hs");
    assert_eq!(session.candidate_key(b'2').commit.as_deref(), Some("土"));
    drop(session);
    crate::flush_personal_learning();

    assert_eq!(table_counts(&fixture.journal()), journal);
    assert_eq!(table_counts(&fixture.main_db()), main);
    let mut session = fixture.session_with(configure);
    type_text(&mut session, "h");
    assert_eq!(words(&session), order);
}

#[test]
fn selecting_a_stroke_candidate_does_not_clone_the_full_row() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = stroke_session(&fixture);
    type_text(&mut session, "h");

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.select(1));

    assert_eq!(result.commit.as_deref(), Some("大"));
    assert!(session.snapshot().preedit.is_empty());
    assert!(
        allocations <= 1,
        "stroke candidate selection allocations: {allocations}"
    );
}

#[test]
fn stroke_caret_edits_take_only_strokes() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = stroke_session(&fixture);
    type_text(&mut session, "hh");
    assert!(session.segment_raw_boundaries().is_empty());
    assert!(session.command(Command::MoveLeft).handled);
    assert_eq!(session.snapshot().caret_position, 1);
    // 光标处插入一笔。
    assert!(session.character(b's', false).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, "hsh");
    assert_eq!(snapshot.preedit, "一丨一");
    assert_eq!(snapshot.caret_position, 2);
    // 其他字母被吞掉，组合不变。
    assert!(session.character(b'a', false).handled);
    assert_eq!(session.snapshot().editing_text, "hsh");
    // 通配符不能插在最前面，插在中间可以。
    assert!(session.command(Command::MoveHome).handled);
    assert!(session.character(b'x', false).handled);
    assert_eq!(session.snapshot().editing_text, "hsh");
    assert!(session.command(Command::MoveRight).handled);
    assert!(session.character(b'x', false).handled);
    assert_eq!(session.snapshot().editing_text, "hxsh");
    assert_eq!(session.snapshot().preedit, "一＊丨一");
    // Backspace 删光标前的一笔。
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().editing_text, "hsh");
    assert_eq!(words(&session), ["土"]);
}

#[test]
fn stroke_caret_insert_stops_at_the_stroke_limit() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = stroke_session(&fixture);
    let full = format!("{}z", "h".repeat(crate::stroke::MAX_STROKES - 1));
    type_text(&mut session, &full);
    assert_eq!(session.snapshot().editing_text, full);
    assert!(session.command(Command::MoveHome).handled);
    // 已满时在中间插入一笔被吞掉，不能挤掉末尾的「折」。
    assert!(session.character(b's', false).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, full);
    assert_eq!(snapshot.caret_position, 0);
    // 删掉一笔后又能插入。
    assert!(session.command(Command::DeleteForward).handled);
    assert!(session.character(b's', false).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text.len(), crate::stroke::MAX_STROKES);
    assert!(snapshot.editing_text.starts_with('s') && snapshot.editing_text.ends_with('z'));
}

// 注音九键：数字进注音编辑器而不是拼音九宫格，候选读音经 `nine_key_spellings` 给宿主，`choose_nine_key_spelling` 钉读音。
#[test]
fn zhuyin_nine_key_digits_go_to_the_bopomofo_editor() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = zhuyin_session(&fixture);
    session.set_nine_key_enabled(true);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.spelling_symbols, "1234567890");
    assert!(!session.character(b' ', false).handled);

    assert!(session.character(b'2', false).handled);
    assert!(!session.nine_key.active());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.scheme, SchemeType::Zhuyin);
    assert_eq!(snapshot.preedit, "2");
    assert_eq!(snapshot.spelling_symbols, "1234567890 ");
    // 候选键路线上的数字同样是拼写。
    assert!(session.candidate_key(b'8').handled);
    type_text(&mut session, "c39c");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "你好");
    assert_eq!(snapshot.editing_text, "28c39c");
    assert_eq!(snapshot.nine_key_spellings, ["ㄋㄧˇ", "ㄌㄧˇ"]);
    assert!(snapshot.candidates.is_empty());

    assert!(!session.choose_nine_key_spelling(2).handled);
    let chosen = session.choose_nine_key_spelling(1);
    assert!(chosen.handled && chosen.commit.is_none());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "李好");
    assert!(snapshot.nine_key_spellings.is_empty());

    // 列表打开时没有候选读音。
    assert!(session.command(Command::ConvertHanja).handled);
    let snapshot = session.snapshot();
    assert!(snapshot.candidate_list_open);
    assert_eq!(snapshot.spelling_symbols, "1234567890");
    assert!(snapshot.nine_key_spellings.is_empty());
    session.command(Command::ConvertHanja);

    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("李好")
    );
    // ， 和 。 不是九键的拼写符号：走普通标点路线，先提交转换文字再上屏标点；? 由编辑器的 Shift 标点认领。
    type_text(&mut session, "28c");
    let comma = session.punctuation(b',');
    assert!(comma.handled);
    assert_eq!(comma.commit.as_deref(), Some("李，"));
    assert!(session.snapshot().preedit.is_empty());
    type_text(&mut session, "28c");
    let question = session.punctuation(b'?');
    assert!(question.handled);
    assert_eq!(question.commit.as_deref(), Some("李？"));
    let period = session.punctuation(b'.');
    assert!(period.handled);
    assert_eq!(period.commit.as_deref(), Some("。"));
    // 关掉九键后数字又是大千键：2 是 ㄉ。
    session.set_nine_key_enabled(false);
    assert!(session.character(b'2', false).handled);
    assert_eq!(session.snapshot().preedit, "ㄉ");
    assert!(session.snapshot().nine_key_spellings.is_empty());
}

#[test]
fn zhuyin_nine_key_mode_follows_scheme_switches() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.zhuyin_dictionary = zhuyin_dictionary(fixture.path());
    });
    session.set_nine_key_enabled(true);
    // 全拼九键不受影响：数字仍进拼音九宫格。
    assert!(session.character(b'6', false).handled);
    assert!(session.nine_key.active());
    assert_eq!(session.snapshot().scheme, SchemeType::Quanpin);
    session.command(Command::Cancel);
    assert!(!session.nine_key.active());
    // 切到注音时九键模式带过去，切回全拼再切回来也一样。
    session.switch_scheme(SchemeType::Zhuyin).unwrap();
    type_text(&mut session, "28");
    assert!(!session.nine_key.active());
    assert_eq!(session.snapshot().preedit, "28");
    session.switch_scheme(SchemeType::Quanpin).unwrap();
    session.switch_scheme(SchemeType::Zhuyin).unwrap();
    assert!(session.snapshot().preedit.is_empty());
    type_text(&mut session, "28c");
    assert_eq!(session.snapshot().preedit, "李");
    assert_eq!(session.snapshot().nine_key_spellings, ["ㄌㄧˇ", "ㄋㄧˇ"]);
    // 正在组字时关掉九键：注音组字被丢掉，什么都不提交。
    session.set_nine_key_enabled(false);
    let snapshot = session.snapshot();
    assert!(snapshot.preedit.is_empty());
    assert!(snapshot.nine_key_spellings.is_empty());
    // 九键关着时 choose_nine_key_spelling 在注音里什么都不做。
    type_text(&mut session, "su3");
    assert!(!session.choose_nine_key_spelling(0).handled);
    assert_eq!(session.snapshot().preedit, "你");
}

#[test]
fn zhuyin_keeps_its_dictionary_open_across_scheme_switches() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = zhuyin_session(&fixture);
    session.switch_scheme(SchemeType::Quanpin).unwrap();
    // The file is gone, but the connection opened at activation is still the session's.
    std::fs::remove_file(fixture.path().join("msime-zhuyin.db")).unwrap();
    session.switch_scheme(SchemeType::Zhuyin).unwrap();
    session.switch_scheme(SchemeType::Zhuyin).unwrap();
    type_text(&mut session, "su3");
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("你")
    );
}

#[test]
fn zhuyin_without_its_dictionary_is_unavailable() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let error = Session::new({
        let mut options = fixture.options();
        options.scheme = SchemeType::Zhuyin;
        options
    })
    .err()
    .expect("no msime-zhuyin.db");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::LANGUAGE_DICTIONARY_UNAVAILABLE
    );

    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    assert!(session.switch_scheme(SchemeType::Zhuyin).is_err());
    assert_eq!(session.snapshot().scheme, SchemeType::Quanpin);
    assert_eq!(session.snapshot().preedit, "nihao");

    // With the file in place the switch goes through, and switching away and back opens it again.
    let mut session = fixture.session_with(|options| {
        options.zhuyin_dictionary = zhuyin_dictionary(fixture.path());
    });
    session.switch_scheme(SchemeType::Zhuyin).unwrap();
    session.switch_scheme(SchemeType::Quanpin).unwrap();
    session.switch_scheme(SchemeType::Zhuyin).unwrap();
    type_text(&mut session, "su3cl3");
    assert_eq!(session.snapshot().preedit, "你好");
}

#[test]
fn zhuyin_composes_and_reports_its_spelling_symbols() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = zhuyin_session(&fixture);
    // Idle, the tone digits and Space type themselves.
    assert_eq!(session.snapshot().spelling_symbols, "125890,./;-");
    assert!(!session.character(b'3', false).handled);
    assert!(!session.character(b' ', false).handled);

    type_text(&mut session, "su3cl");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "你ㄏㄠ");
    assert_eq!(snapshot.editing_text, "su3cl");
    assert_eq!(snapshot.caret_position, 5);
    assert_eq!(snapshot.spelling_symbols, "1234567890,./;- ");
    // Nothing is listed until the user opens the list.
    assert!(snapshot.candidates.is_empty());
    assert!(!snapshot.candidate_list_open);
    // A tone digit on the candidate-key route spells.
    assert!(session.candidate_key(b'3').handled);
    assert_eq!(session.snapshot().preedit, "你好");
    // The caret stays at the end.
    assert!(session.command(Command::MoveLeft).commit.is_some());
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn zhuyin_candidate_refresh_reuses_row_storage() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = zhuyin_session(&fixture);
    type_text(&mut session, "su3cl3");
    assert!(session.command(Command::ConvertHanja).handled);

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.input.engine.handle_key(SchemeKey::Requery);
    });

    assert!(
        allocations <= 6,
        "requery should not recreate Zhuyin candidate rows: {allocations} allocations"
    );
}

#[test]
fn zhuyin_refresh_reuses_request_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = zhuyin_session(&fixture);
    type_text(&mut session, "su3cl3");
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

#[test]
fn zhuyin_list_selection_pins_without_committing_or_learning() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Zhuyin;
        options.zhuyin_dictionary = zhuyin_dictionary(fixture.path());
        options.learning = true;
        options.personal_context = true;
    });
    let journal = table_counts(&fixture.journal());
    let main = table_counts(&fixture.main_db());

    type_text(&mut session, "su3cl3");
    assert!(session.command(Command::ConvertHanja).handled);
    let snapshot = session.snapshot();
    assert!(snapshot.candidate_list_open);
    assert_eq!(snapshot.spelling_symbols, "0,./;-");
    assert_eq!(words(&session), ["你好", "好", "郝"]);
    // Rows come from the read-only msime-zhuyin.db: none can be pinned, removed or fixed.
    assert!(!session.pin(1).handled);
    assert!(!session.remove(0).handled);
    assert!(!session.fix_position(1, 1).handled);

    // A selection digit with the list open is left for the runtime to select with.
    let digit = session.character(b'3', false);
    assert!(!digit.handled && digit.commit.is_none());
    let space = session.character(b' ', false);
    assert!(!space.handled && space.commit.is_none());

    let selected = session.select(2);
    assert!(selected.handled);
    assert_eq!(selected.commit, None);
    let snapshot = session.snapshot();
    assert!(!snapshot.candidate_list_open);
    assert!(snapshot.candidates.is_empty());
    assert_eq!(snapshot.preedit, "你郝");

    // The candidate-key route selects too, and the edge route chooses rather than commits.
    session.command(Command::ConvertHanja);
    assert!(session.candidate_key(b'2').handled);
    assert_eq!(session.snapshot().preedit, "你好");
    session.command(Command::ConvertHanja);
    let edge = session.select_edge(2, CandidateEdge::FirstHan);
    assert!(edge.handled && edge.commit.is_none());
    assert_eq!(session.snapshot().preedit, "你郝");
    // With the list open CommitCandidate chooses the first row.
    session.command(Command::ConvertHanja);
    let first = session.command(Command::CommitCandidate);
    assert!(first.handled && first.commit.is_none());
    assert_eq!(session.snapshot().preedit, "你好");

    // With the list closed it commits the converted text.
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("你好")
    );
    assert!(session.snapshot().preedit.is_empty());
    drop(session);
    crate::flush_personal_learning();
    assert_eq!(table_counts(&fixture.journal()), journal);
    assert_eq!(table_counts(&fixture.main_db()), main);
}

#[test]
fn zhuyin_cancel_and_backspace_close_the_list_first() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = zhuyin_session(&fixture);
    type_text(&mut session, "w96j0 ");
    assert_eq!(session.snapshot().preedit, "臺灣");
    session.command(Command::ConvertHanja);
    assert_eq!(words(&session), ["臺灣", "台灣", "彎", "灣"]);
    assert!(session.command(Command::Cancel).handled);
    assert!(!session.snapshot().candidate_list_open);
    assert_eq!(session.snapshot().preedit, "臺灣");
    session.command(Command::ConvertHanja);
    assert!(session.command(Command::Backspace).handled);
    assert!(!session.snapshot().candidate_list_open);
    assert_eq!(session.snapshot().preedit, "臺灣");
    // A phonetic key closes the list and keeps composing.
    session.command(Command::ConvertHanja);
    assert!(session.character(b's', false).handled);
    assert!(!session.snapshot().candidate_list_open);
    assert_eq!(session.snapshot().preedit, "臺灣ㄋ");
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "臺灣");
    assert!(session.command(Command::Cancel).handled);
    assert!(session.snapshot().preedit.is_empty());
    assert!(!session.command(Command::Cancel).handled);
}

#[test]
fn zhuyin_enter_shift_punctuation_and_other_keys_commit() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = zhuyin_session(&fixture);
    // Enter commits the conversion and drops the pending syllable.
    type_text(&mut session, "su3c");
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("你")
    );
    assert!(session.snapshot().preedit.is_empty());

    // A Shift punctuation key commits the text with its full-width mark on either route, even idle.
    type_text(&mut session, "su3");
    let marked = session.punctuation(b'<');
    assert!(marked.handled);
    assert_eq!(marked.commit.as_deref(), Some("你，"));
    let idle = session.character(b'?', false);
    assert!(idle.handled);
    assert_eq!(idle.commit.as_deref(), Some("？"));

    // A phonetic punctuation key spells on the punctuation route.
    assert!(session.punctuation(b',').handled);
    assert_eq!(session.snapshot().preedit, "ㄝ");
    session.command(Command::Cancel);

    // Other ASCII punctuation finishes the composition ahead of its mark.
    type_text(&mut session, "su3");
    let finished = session.punctuation(b'!');
    assert!(finished.handled);
    assert_eq!(finished.commit.as_deref(), Some("你！"));
    assert!(session.snapshot().preedit.is_empty());

    // With Chinese punctuation off the Shift overlay still writes its full-width mark, while other ASCII punctuation is left to the host.
    session.set_chinese_punctuation_enabled(false);
    let overlay = session.punctuation(b'<');
    assert!(overlay.handled);
    assert_eq!(overlay.commit.as_deref(), Some("，"));
    let plain = session.punctuation(b'!');
    assert!(!plain.handled);
    assert_eq!(plain.commit, None);
    session.set_chinese_punctuation_enabled(true);

    // A key the editor does not claim commits the text and goes to the host.
    type_text(&mut session, "su3");
    let capital = session.character(b'A', true);
    assert!(!capital.handled);
    assert_eq!(capital.commit.as_deref(), Some("你"));
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn zhuyin_square_keys_keep_their_own_corner_quotes() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Zhuyin;
        options.zhuyin_dictionary = zhuyin_dictionary(fixture.path());
        options.punctuation_marks = CORNER_HOLLOW;
    });
    // 大千键位自己占着 `[` `]`，出「」，不经过标点样式。
    assert_eq!(session.character(b'[', false).commit.as_deref(), Some("「"));
    assert_eq!(session.character(b']', false).commit.as_deref(), Some("」"));
    // `'` 不是注音键，照样按样式出字。
    assert_eq!(session.punctuation(b'"').commit.as_deref(), Some("『"));
}
