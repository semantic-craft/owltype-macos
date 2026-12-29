use super::*;

#[test]
fn quanpin_host_preedit_preserves_case_and_shuangpin_display_preference() {
    let root = tempfile::tempdir().unwrap();
    let mut options = options(root.path());
    let mut session = Session::new(&options).unwrap();
    for byte in b"niHao" {
        assert!(
            session
                .character(*byte, byte.is_ascii_uppercase())
                .unwrap()
                .handled
        );
    }
    assert_eq!(session.snapshot().unwrap().preedit, "niHao");
    assert_eq!(session.snapshot().unwrap().editing_text, "niHao");
    drop(session);
    options.scheme = SchemeType::Shuangpin as u8;
    for (raw_display, expected) in [(true, "nihc"), (false, "ni'hao")] {
        options.shuangpin_preedit_uses_raw = raw_display;
        let mut session = Session::new(&options).unwrap();
        type_text(&mut session, b"nihc");
        assert_eq!(session.snapshot().unwrap().preedit, expected);
        assert_eq!(session.snapshot().unwrap().editing_text, "nihc");
    }
}

#[test]
fn normalizes_full_pinyin_using_the_expected_word_length() {
    assert_eq!(normalize_full_pinyin("xian", 1), "xian");
    assert_eq!(normalize_full_pinyin("xian", 2), "xi'an");
    assert_eq!(
        normalize_full_pinyin("a'ba'la'ti'ya'yun'hai", 7),
        "a'ba'la'ti'ya'yun'hai"
    );
    assert_eq!(normalize_full_pinyin("xian", 3), "");
    assert_eq!(normalize_full_pinyin("ni'hao'", 2), "");
}

#[test]
fn english_phonetics_answer_known_words_in_order() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("en-phonetic.db");
    pronunciation_database(&path, "en_phonetic", 1);
    let words = vec!["sky".to_owned(), "unknown".to_owned(), "love".to_owned()];
    assert_eq!(
        english_phonetics(path.to_str().unwrap(), &words).unwrap(),
        vec!["skaɪ", "", "lʌv"]
    );
    assert!(english_phonetics(path.to_str().unwrap(), &[])
        .unwrap()
        .is_empty());
}

#[test]
fn english_phonetics_refuse_another_kind_version_or_a_missing_file() {
    let directory = tempfile::tempdir().unwrap();
    let words = vec!["love".to_owned()];
    let gloss = directory.path().join("gloss.db");
    pronunciation_database(&gloss, "zh_gloss", 1);
    assert!(english_phonetics(gloss.to_str().unwrap(), &words).is_err());
    let future = directory.path().join("future.db");
    pronunciation_database(&future, "en_phonetic", 2);
    assert!(english_phonetics(future.to_str().unwrap(), &words).is_err());
    let missing = directory.path().join("missing.db");
    assert!(english_phonetics(missing.to_str().unwrap(), &words).is_err());
    assert!(english_phonetics("", &words).is_err());
    assert!(
        !missing.exists(),
        "a read-only open must not create the file"
    );
}

#[test]
fn helpcode_settings_reach_the_real_engine() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    for schema in [
        "lantian",
        "ziranma",
        "shouyou2_0",
        "shouyouplus",
        "xiaohe",
        "jiajia",
        "wubi86",
    ] {
        value.helpcode_schema = schema.into();
        for enabled in [false, true] {
            value.helpcode = enabled;
            let mut session = Session::new(&value).unwrap();
            type_text(&mut session, b"ni");
            assert!(session.character(b'H', true).unwrap().handled);
            let snapshot = session.snapshot().unwrap();
            assert_eq!(snapshot.preedit, if enabled { "ni'H" } else { "niH" });
            assert_eq!(snapshot.editing_text, "niH");
        }
    }
    value.helpcode_schema = "unknown".into();
    assert!(Session::new(&value).is_err());
}

// #10731：宿主快照带着前导键，`preedit` 里已经插好，光标落在 `preedit` 末尾；`editing_text` 和 `caret_position` 仍是按键原文。
#[test]
fn helpcode_trigger_reaches_the_host_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.helpcode = true;
    value.helpcode_trigger_key = Some(b';');
    let mut session = Session::new(&value).unwrap();
    type_text(&mut session, b"ni");
    assert_eq!(session.snapshot().unwrap().helpcode_trigger, None);
    assert!(session.character(b';', false).unwrap().handled);
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.preedit, "ni;");
    assert_eq!(snapshot.preedit_caret, 3);
    assert_eq!(snapshot.editing_text, "ni");
    assert_eq!(snapshot.caret_position, 2);
    assert_eq!(
        snapshot.helpcode_trigger,
        Some(crate::HelpcodeTrigger {
            key: ';',
            position: 2
        })
    );
    type_text(&mut session, b"f");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.preedit, "ni';F");
    assert_eq!(snapshot.preedit_caret, 5);
    assert_eq!(snapshot.editing_text, "niF");
    type_text(&mut session, b"r");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.preedit, "ni'FR");
    assert_eq!(snapshot.preedit_caret, 5);
    assert_eq!(snapshot.helpcode_trigger, None);
}

/// #10632：双拼选了「拼音分词」时 `preedit` 是展开的全拼，组字光标要按音节落在 `preedit` 里，而不是拿原文的偏移去数 `preedit` 的字母（那样 `uiui` 打完光标落在 `shi's|hi`）。
#[test]
fn expanded_shuangpin_preedit_carries_the_caret_by_syllable() {
    let dir = tempfile::tempdir().unwrap();
    let mut options = options(dir.path());
    options.scheme = SchemeType::Shuangpin as u8;
    options.shuangpin_preedit_uses_raw = false;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"uiui");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.preedit, "shi'shi");
    assert_eq!(snapshot.caret_position, 4);
    assert_eq!(snapshot.preedit_caret, 7);
    // 左移一个字母进到第二个单位中间，按单位起点算：第一个音节后面、隔音符前面。
    session.command(Command::MoveLeft).unwrap();
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.caret_position, 3);
    assert_eq!(snapshot.preedit_caret, 3);
    session.command(Command::MoveLeft).unwrap();
    assert_eq!(session.snapshot().unwrap().preedit_caret, 3);
    session.command(Command::MoveHome).unwrap();
    assert_eq!(session.snapshot().unwrap().preedit_caret, 0);

    // 「原始按键」时 `preedit` 就是按键，光标照搬。
    options.shuangpin_preedit_uses_raw = true;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"uiui");
    session.command(Command::MoveLeft).unwrap();
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.preedit, "uiui");
    assert_eq!(snapshot.preedit_caret, snapshot.caret_position);
}

/// #10717：「双拼分隔」画按音节切开的原始按键（自然码 `nimf` → `ni'mf`），按键原文和提交仍是 `nimf`；光标按字母数越过插入的隔音符，落在音节边界时停在隔音符前面。
#[test]
fn separated_shuangpin_preedit_keeps_the_keys_and_carries_the_caret() {
    let dir = tempfile::tempdir().unwrap();
    let mut options = options(dir.path());
    options.scheme = SchemeType::Shuangpin as u8;
    options.shuangpin_profile = 1;
    options.shuangpin_preedit_uses_raw = true;
    options.shuangpin_preedit_separated = true;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"nimf");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.preedit, "ni'mf");
    assert_eq!(snapshot.editing_text, "nimf");
    assert_eq!(snapshot.caret_position, 4);
    assert_eq!(snapshot.preedit_caret, 5);
    // 左移进第二个音节中间：三个字母之后，越过插入的隔音符。
    session.command(Command::MoveLeft).unwrap();
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.caret_position, 3);
    assert_eq!(snapshot.preedit_caret, 4);
    // 音节边界：停在隔音符前面。
    session.command(Command::MoveLeft).unwrap();
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.caret_position, 2);
    assert_eq!(snapshot.preedit_caret, 2);
    session.command(Command::MoveHome).unwrap();
    assert_eq!(session.snapshot().unwrap().preedit_caret, 0);
    drop(session);

    // 打到一半的音节和用户自己打的隔音符都照原样留着；字面输入（句中大写）与拼音分词一样画按键原文，不切。
    for (typed, expected) in [
        (&b"wom"[..], "wo'm"),
        (b"woMf", "woMf"),
        (b"wo'mf", "wo'mf"),
        (b"womf'", "wo'mf'"),
    ] {
        let mut session = Session::new(&options).unwrap();
        for byte in typed {
            session.character(*byte, byte.is_ascii_uppercase()).unwrap();
        }
        let snapshot = session.snapshot().unwrap();
        assert_eq!(
            snapshot.preedit,
            expected,
            "{}",
            String::from_utf8_lossy(typed)
        );
        assert_eq!(snapshot.preedit_caret, expected.chars().count());
    }

    // 拼音分词时不读这一项：仍画展开的全拼。
    options.shuangpin_preedit_uses_raw = false;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"nimf");
    assert_eq!(session.snapshot().unwrap().preedit, "ni'men");

    // 缺省（不分隔）仍是原始按键。
    options.shuangpin_preedit_uses_raw = true;
    options.shuangpin_preedit_separated = false;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"nimf");
    assert_eq!(session.snapshot().unwrap().preedit, "nimf");
}

/// Xiaohe keeps two finals on K, and a host-side copy of the keymap once listed only one of them.
#[test]
fn shuangpin_key_hints_keep_every_unit_a_key_carries() {
    let hints: std::collections::HashMap<String, String> = shuangpin_key_hints("xiaohe")
        .into_iter()
        .map(|entry| (entry.key, entry.hint))
        .collect();
    assert_eq!(hints.get("K").map(String::as_str), Some("ing uai"));
    assert_eq!(hints.get("V").map(String::as_str), Some("zh / ui ü"));
}

/// 粤语双拼没有普通话双拼的方案名，宿主用保留名取它的键面；这个名字不会被当成普通话方案。
#[test]
fn shuangpin_key_hints_answer_for_cantonese_shuangpin_by_its_reserved_name() {
    let hints: std::collections::HashMap<String, String> =
        shuangpin_key_hints(super::super::CANTONESE_SHUANGPIN_HINTS)
            .into_iter()
            .map(|entry| (entry.key, entry.hint))
            .collect();
    assert_eq!(hints.len(), 27);
    assert_eq!(hints.get("I").map(String::as_str), Some("gw / i"));
    assert_eq!(hints.get(";").map(String::as_str), Some("ik ing"));
    assert!(shuangpin_zero_initials(super::super::CANTONESE_SHUANGPIN_HINTS).is_empty());
    assert_eq!(
        shuangpin_uses_semicolon(super::super::CANTONESE_SHUANGPIN_HINTS),
        None
    );
}

#[test]
fn real_engine_exposes_nine_key_mode_and_spelling_choices() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(&options(dir.path())).unwrap();
    assert!(!session.snapshot().unwrap().nine_key);
    assert!(!session.character(b'6', false).unwrap().handled);
    session.set_nine_key_enabled(true).unwrap();
    assert!(session.snapshot().unwrap().nine_key);
    assert!(session.character(b'6', false).unwrap().handled);
    let snapshot = session.snapshot().unwrap();
    assert!(!snapshot.nine_key_spellings.is_empty());
    assert!(
        !session
            .choose_nine_key_spelling(snapshot.nine_key_spellings.len())
            .unwrap()
            .handled
    );
    assert!(session.choose_nine_key_spelling(0).unwrap().handled);
    session.command(Command::Cancel).unwrap();
    session.set_nine_key_enabled(false).unwrap();
    assert!(!session.snapshot().unwrap().nine_key);
}

/// 14 键：快照的 `nine_key` 只表示九键，`key_grid` 说出是哪种网格；组码只从 `grid_key` 进来，硬件字母照常走全拼。
#[test]
fn real_engine_reports_the_fourteen_key_grid_apart_from_nine_key() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(&options(dir.path())).unwrap();
    assert_eq!(session.snapshot().unwrap().key_grid, None);
    session
        .set_key_grid(Some(crate::KeyGrid::FourteenKey))
        .unwrap();
    let snapshot = session.snapshot().unwrap();
    assert!(!snapshot.nine_key);
    assert_eq!(snapshot.key_grid, Some(crate::KeyGrid::FourteenKey));
    assert!(session.character(b'q', false).unwrap().handled);
    assert_eq!(session.snapshot().unwrap().editing_text, "q");
    assert!(!session.grid_key(b'n').unwrap().handled);
    session.command(Command::Cancel).unwrap();
    assert!(session.grid_key(b'n').unwrap().handled);
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.editing_text, "b");
    assert!(!snapshot.nine_key_spellings.is_empty());
    session.command(Command::Cancel).unwrap();

    session.set_nine_key_enabled(true).unwrap();
    let snapshot = session.snapshot().unwrap();
    assert!(snapshot.nine_key);
    assert_eq!(snapshot.key_grid, Some(crate::KeyGrid::NineKey));
    assert!(!session.grid_key(b'n').unwrap().handled);
    session.set_key_grid(None).unwrap();
    let snapshot = session.snapshot().unwrap();
    assert!(!snapshot.nine_key);
    assert_eq!(snapshot.key_grid, None);
}

#[test]
fn real_engine_cycles_the_last_japanese_kana_variant() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = 3;
    let mut session = Session::new(&value).unwrap();
    for character in b"ka" {
        assert!(session.character(*character, false).unwrap().handled);
    }
    assert_eq!(session.snapshot().unwrap().reading, "か");
    assert!(session.command(Command::CycleKanaVariant).unwrap().handled);
    assert_eq!(session.snapshot().unwrap().reading, "が");
    assert!(session.command(Command::CycleKanaVariant).unwrap().handled);
    assert_eq!(session.snapshot().unwrap().reading, "か");
}

/// 末尾单个 `n` 在宿主画出的读音里还是字母（#6997）：只打一个 `n` 不会立刻变成ん，`nn` 退格一次能看到变化；`reading` 仍是确定时上屏的读音。
#[test]
fn japanese_display_reading_keeps_a_trailing_lone_n() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = 3;
    let mut session = Session::new(&value).unwrap();
    let readings = |session: &Session| {
        let snapshot = session.snapshot().unwrap();
        (snapshot.display_reading, snapshot.reading)
    };
    assert!(session.character(b'n', false).unwrap().handled);
    assert_eq!(readings(&session), ("n".to_owned(), "ん".to_owned()));
    assert!(session.character(b'n', false).unwrap().handled);
    assert_eq!(readings(&session), ("ん".to_owned(), "ん".to_owned()));
    assert!(session.command(Command::Backspace).unwrap().handled);
    assert_eq!(readings(&session), ("n".to_owned(), "ん".to_owned()));
    assert!(session.command(Command::Backspace).unwrap().handled);
    assert_eq!(readings(&session), (String::new(), String::new()));
    type_text(&mut session, b"kan");
    assert_eq!(readings(&session), ("かn".to_owned(), "かん".to_owned()));
    let committed = session.command(Command::CommitReading).unwrap();
    assert!(committed.has_commit);
    assert_eq!(committed.commit, "かん");

    // 其他方案画的读音不变。
    let mut value = options(dir.path());
    value.scheme = 4;
    let mut korean = Session::new(&value).unwrap();
    type_text(&mut korean, b"gks");
    let snapshot = korean.snapshot().unwrap();
    assert!(!snapshot.reading.is_empty());
    assert_eq!(snapshot.display_reading, snapshot.reading);
}

#[test]
fn real_engine_composes_korean_with_the_hangul_as_its_reading() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = 4;
    let mut session = Session::new(&value).unwrap();
    let mut committed = String::new();
    for character in b"gksrmf" {
        let result = session.character(*character, false).unwrap();
        assert!(result.handled);
        committed.push_str(&result.commit);
    }
    assert_eq!(committed, "한");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.scheme, 4);
    assert_eq!(snapshot.preedit, "글");
    assert_eq!(snapshot.reading, "글");
    assert_eq!(snapshot.editing_text, "rmf");
    assert_eq!(snapshot.caret_position, 3);
    assert!(snapshot.candidates.is_empty() && snapshot.candidate_sources.is_empty());
    assert!(snapshot.segment_raw_boundaries.is_empty());
    assert!(!session.online_query().unwrap().available);

    // Enter commits the syllable and leaves the key to the host; nothing is learned as an English word.
    let result = session.command(Command::CommitRaw).unwrap();
    assert!(!result.handled);
    assert!(result.has_commit);
    assert_eq!(result.commit, "글");
    assert_eq!(result.diagnostic, "");
    assert!(!Path::new(&value.dictionaries)
        .join("msime-english.db")
        .exists());

    // The raw commit without learning behaves the same, and punctuation stays ASCII.
    session.character(b'r', false).unwrap();
    let result = session.command(Command::CommitRawWithoutLearning).unwrap();
    assert_eq!((result.handled, result.commit.as_str()), (false, "ㄱ"));
    session.character(b'r', false).unwrap();
    session.character(b'k', false).unwrap();
    let result = session.punctuation(b',').unwrap();
    assert_eq!((result.handled, result.commit.as_str()), (true, "가,"));
}

#[test]
fn the_korean_hanja_list_reports_itself_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = 4;
    let mut session = Session::new(&value).unwrap();
    type_text(&mut session, b"gks");
    let snapshot = session.snapshot().unwrap();
    assert!(!snapshot.candidate_list_open);
    assert!(snapshot.candidates.is_empty());

    assert!(session.command(Command::ConvertHanja).unwrap().handled);
    let snapshot = session.snapshot().unwrap();
    assert!(snapshot.candidate_list_open);
    assert!(snapshot
        .candidates
        .iter()
        .any(|candidate| candidate == "韓"));

    // The same command closes it again.
    assert!(session.command(Command::ConvertHanja).unwrap().handled);
    let snapshot = session.snapshot().unwrap();
    assert!(!snapshot.candidate_list_open);
    assert!(snapshot.candidates.is_empty());
}

#[test]
fn schemes_without_an_openable_list_never_report_one_open() {
    let dir = tempfile::tempdir().unwrap();
    for scheme in 0..4 {
        let mut value = options(dir.path());
        value.scheme = scheme;
        let mut session = Session::new(&value).unwrap();
        type_text(&mut session, b"ka");
        assert!(!session.command(Command::ConvertHanja).unwrap().handled);
        assert!(!session.snapshot().unwrap().candidate_list_open);
    }
}

// 笔画的快照：`preedit` 与 `reading` 是笔画字形，`editing_text` 与光标是键入的 ASCII 字母；Enter 上屏字母串，两条 CommitRaw 都不学习。
#[test]
fn stroke_snapshot_draws_glyphs_and_edits_letters() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("msime-stroke.db");
    crate::stroke::fixture::build(&path);
    let mut value = options(dir.path());
    value.scheme = 9;
    value.stroke_dictionary = path.to_str().unwrap().to_owned();
    let mut session = Session::new(&value).unwrap();
    type_text(&mut session, b"hsx");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.scheme, 9);
    assert_eq!(snapshot.preedit, "一丨＊");
    assert_eq!(snapshot.reading, "一丨＊");
    assert_eq!(snapshot.editing_text, "hsx");
    assert_eq!(snapshot.caret_position, 3);
    assert!(snapshot.segment_raw_boundaries.is_empty());
    assert!(!snapshot.candidate_list_open);
    assert_eq!(snapshot.candidates, ["土"]);
    assert_eq!(snapshot.candidate_codes, ["hsx"]);

    let result = session.command(Command::CommitRaw).unwrap();
    assert_eq!((result.handled, result.commit.as_str()), (true, "hsx"));
    type_text(&mut session, b"pn");
    let result = session.command(Command::CommitRawWithoutLearning).unwrap();
    assert_eq!((result.handled, result.commit.as_str()), (true, "pn"));
    assert!(session.snapshot().unwrap().reading.is_empty());
}

#[test]
fn zhuyin_command_sixteen_opens_a_list_whose_selection_commits_nothing() {
    use crate::language_dictionary::{FORMAT_VERSION, METADATA_FORMAT_VERSION, SCHEMA};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("msime-zhuyin.db");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch(SCHEMA).unwrap();
    connection
        .execute(
            "INSERT INTO metadata VALUES (?1, ?2)",
            (METADATA_FORMAT_VERSION, FORMAT_VERSION.to_string()),
        )
        .unwrap();
    connection
        .execute_batch(
            "INSERT INTO syllables VALUES ('ㄋㄧˇ');\
             INSERT INTO entries VALUES ('ㄋㄧˇ','你',1000),('ㄋㄧˇ','妳',300);",
        )
        .unwrap();
    drop(connection);
    let mut value = options(dir.path());
    value.scheme = 6;
    value.zhuyin_dictionary = path.to_str().unwrap().to_owned();
    let mut session = Session::new(&value).unwrap();
    type_text(&mut session, b"su3");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.preedit, "你");
    assert_eq!(snapshot.reading, "你");
    assert_eq!(snapshot.editing_text, "su3");
    assert!(!snapshot.candidate_list_open);

    assert!(session.command(Command::ConvertHanja).unwrap().handled);
    let snapshot = session.snapshot().unwrap();
    assert!(snapshot.candidate_list_open);
    assert_eq!(snapshot.candidates, ["你", "妳"]);

    let result = session.select(1).unwrap();
    assert!(result.handled);
    assert!(!result.has_commit);
    let snapshot = session.snapshot().unwrap();
    assert!(!snapshot.candidate_list_open);
    assert_eq!(snapshot.preedit, "妳");

    let result = session.command(Command::CommitRaw).unwrap();
    assert_eq!((result.handled, result.commit.as_str()), (true, "妳"));
}

// 注音九键经宿主接口开启：数字拼音节，`nine_key_spellings` 给出候选读音，越界下标 unhandled，合法下标钉读音。
#[test]
fn zhuyin_nine_key_exposes_reading_choices() {
    use crate::language_dictionary::{FORMAT_VERSION, METADATA_FORMAT_VERSION, SCHEMA};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("msime-zhuyin.db");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch(SCHEMA).unwrap();
    connection
        .execute(
            "INSERT INTO metadata VALUES (?1, ?2)",
            (METADATA_FORMAT_VERSION, FORMAT_VERSION.to_string()),
        )
        .unwrap();
    connection
        .execute_batch(
            "INSERT INTO syllables VALUES ('ㄋㄧˇ'),('ㄌㄧˇ');\
             INSERT INTO entries VALUES ('ㄋㄧˇ','你',1000),('ㄌㄧˇ','李',1200);",
        )
        .unwrap();
    drop(connection);
    let mut value = options(dir.path());
    value.scheme = 6;
    value.zhuyin_dictionary = path.to_str().unwrap().to_owned();
    let mut session = Session::new(&value).unwrap();
    session.set_nine_key_enabled(true).unwrap();
    assert!(session.snapshot().unwrap().nine_key);
    type_text(&mut session, b"28c");
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.reading, "李");
    assert_eq!(snapshot.editing_text, "28c");
    assert_eq!(snapshot.nine_key_spellings, ["ㄌㄧˇ", "ㄋㄧˇ"]);
    assert!(
        !session
            .choose_nine_key_spelling(snapshot.nine_key_spellings.len())
            .unwrap()
            .handled
    );
    assert!(session.choose_nine_key_spelling(1).unwrap().handled);
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.reading, "你");
    assert!(snapshot.nine_key_spellings.is_empty());
    let result = session.command(Command::CommitRaw).unwrap();
    assert_eq!((result.handled, result.commit.as_str()), (true, "你"));
    session.set_nine_key_enabled(false).unwrap();
    assert!(!session.snapshot().unwrap().nine_key);
}

// 随包的 msime-english.db 按 Google unigram 计数给权重（这里的两个词都常见到能坐首选之后的优先位置，见 `english::takes_priority_slot`），拼音词库用的是自己的尺度，英文权重说明不了中文权重的高低（#1040、#1063 两次按权重提英文都撤回了）。所以输入能切成完整音节时（这里的 `ni`），混输从不让英文领先拼音的首选：不凭随包权重，不因为上屏过，也不因为置顶过；置顶只在英文词之间调顺序。英文只在拼音拆不开、英文完全匹配整段输入，或者用户把它固定在第一位时才领先，那条规则不比较权重，见 `CandidateQueries::mixed`。
#[test]
fn mixed_english_never_outranks_chinese_on_complete_pinyin() {
    const ENGLISH: u8 = 4;
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.learning = true;
    value.english_minimum_prefix = 2;
    for directory in [&value.resources, &value.dictionaries] {
        let directory = Path::new(directory);
        Connection::open(directory.join("msime-pinyin.db"))
            .unwrap()
            .execute_batch(
                "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
                 INSERT INTO tbl_1_n VALUES('ni','n','你',2000);
                 INSERT INTO tbl_1_n VALUES('ni','n','倪',1000);
                 CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
                 CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);",
            )
            .unwrap();
        Connection::open(directory.join("msime-english.db"))
            .unwrap()
            .execute_batch(&format!(
                "{ENGLISH_SCHEMA}
                 INSERT INTO english_words VALUES('nimbus','Nimbus',5000000);
                 INSERT INTO english_words VALUES('ninja','Ninja',3000000);"
            ))
            .unwrap();
    }
    let mut session = Session::new(&value).unwrap();
    let typed = |session: &mut Session| {
        session.command(Command::Cancel).unwrap();
        for character in b"ni" {
            assert!(session.character(*character, false).unwrap().handled);
        }
        let snapshot = session.snapshot().unwrap();
        assert_eq!(
            snapshot.candidate_sources.first(),
            Some(&0),
            "an English word took the first seat: {:?}",
            snapshot.candidates
        );
        assert_eq!(snapshot.candidates[0], "你", "{:?}", snapshot.candidates);
        snapshot
    };
    let index_of = |snapshot: &EngineSnapshot, word: &str| {
        snapshot
            .candidates
            .iter()
            .zip(&snapshot.candidate_sources)
            .position(|(candidate, source)| candidate == word && *source == ENGLISH)
            .unwrap_or_else(|| panic!("{word} is not offered: {:?}", snapshot.candidates))
    };

    let snapshot = typed(&mut session);
    assert_eq!(
        snapshot.candidates[1], "Nimbus",
        "{:?}",
        snapshot.candidates
    );
    session.select(index_of(&snapshot, "Nimbus")).unwrap();
    typed(&mut session);
    let snapshot = typed(&mut session);
    let ninja = index_of(&snapshot, "Ninja");
    assert!(session.pin_candidate(ninja).unwrap().handled);
    let snapshot = typed(&mut session);
    assert_eq!(snapshot.candidates[1], "Ninja", "{:?}", snapshot.candidates);
}

#[test]
fn english_completions_validate_and_lowercase_the_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let resources = dir.path().to_str().unwrap();
    let message = |prefix: &str, limit| {
        english_completions(resources, prefix, limit)
            .unwrap_err()
            .to_string()
    };
    assert_eq!(message("he", 0), "Invalid English completion limit");
    assert_eq!(message("he", 33), "Invalid English completion limit");
    assert_eq!(message("he1", 5), "Invalid English completion prefix");
    assert_eq!(
        english_completions(resources, "", 5).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(message("he", 5), "English dictionary unavailable");
    Connection::open(dir.path().join("msime-english.db"))
        .unwrap()
        .execute_batch(&format!(
            "{ENGLISH_SCHEMA}
             INSERT INTO english_words VALUES('hello','Hello',10);
             INSERT INTO english_words VALUES('help','help',20);
             INSERT INTO english_words VALUES('world','world',30);"
        ))
        .unwrap();
    assert_eq!(
        english_completions(resources, "HEL", 32).unwrap(),
        vec!["help", "Hello"]
    );
    assert_eq!(
        english_completions(resources, "hel", 1).unwrap(),
        vec!["help"]
    );
}

#[test]
fn missing_builtin_helpcode_uses_host_fallback_for_annotations_and_filtering() {
    let root = tempfile::tempdir().unwrap();
    let mut options = helpcode_fixture(root.path(), "", "");
    std::fs::remove_file(
        Path::new(&options.resources).join("helpcodes/zrm_helpcode_big_unique.txt"),
    )
    .unwrap();
    let fallback = root.path().join("bundle");
    std::fs::create_dir_all(fallback.join("helpcodes")).unwrap();
    for (file, table) in [
        ("zrm_helpcode_big_unique.txt", "你=ab\n好=cd\n拟=ef\n"),
        ("xiaohe_helpcode.txt", "你=gh\n好=ij\n拟=kl\n"),
    ] {
        std::fs::write(fallback.join("helpcodes").join(file), table).unwrap();
    }
    options.helpcode_fallback_resources = Some(fallback.to_str().unwrap().to_owned());
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"nihao");
    assert!(session
        .snapshot()
        .unwrap()
        .candidate_annotations
        .iter()
        .any(|a| a.to_ascii_uppercase().contains("AC")));
    session.character(b'E', true).unwrap();
    let view = session.snapshot().unwrap();
    assert_eq!(view.candidates[0], "拟好");

    session.command(Command::Cancel).unwrap();
    session
        .set_helpcode_table(Some(std::sync::Arc::new(
            crate::helpcode::HelpcodeKeymap::default(),
        )))
        .unwrap();
    session.set_helpcode_table(None).unwrap();
    type_text(&mut session, b"nihao");
    session.character(b'E', true).unwrap();
    assert_eq!(session.snapshot().unwrap().candidates[0], "拟好");

    // 重建和方案切换均保留宿主回退目录。
    options.helpcode_schema = "xiaohe".into();
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"nihao");
    assert!(session
        .snapshot()
        .unwrap()
        .candidate_annotations
        .iter()
        .any(|a| a.to_ascii_uppercase().contains("GI")));
}

#[test]
fn helpcode_display_toggle_keeps_candidates_and_filtering_enabled() {
    let root = tempfile::tempdir().unwrap();
    let mut options = helpcode_fixture(root.path(), "", "你=ab\n好=cd\n拟=ef\n");
    let mut candidates = None;
    for visible in [true, false, true] {
        options.show_helpcode = visible;
        let mut session = Session::new(&options).unwrap();
        type_text(&mut session, b"nihao");
        let view = session.snapshot().unwrap();
        assert!(!view.candidates.is_empty());
        if let Some(previous) = &candidates {
            assert_eq!(&view.candidates, previous);
        }
        candidates = Some(view.candidates.clone());
        assert_eq!(
            view.candidate_annotations
                .iter()
                .any(|value| !value.is_empty()),
            visible,
            "{:?}",
            view.candidate_annotations
        );
        assert!(session.character(b'A', true).unwrap().handled);
    }
}

#[test]
fn wubi_reverse_codes_are_shown_only_in_the_wubi_scheme() {
    let extra = "INSERT INTO wubi86 VALUES('wqvb','你好',300);";

    let quanpin_root = tempfile::tempdir().unwrap();
    let mut quanpin = helpcode_fixture(quanpin_root.path(), extra, "");
    quanpin.show_helpcode = false;
    let mut session = Session::new(&quanpin).unwrap();
    type_text(&mut session, b"nihao");
    let view = session.snapshot().unwrap();
    let index = view
        .candidates
        .iter()
        .position(|word| word == "你好")
        .unwrap();
    // 全拼方案不附五笔反查码。
    assert!(!view.candidate_annotations[index].contains("wqvb"));

    let mixed_root = tempfile::tempdir().unwrap();
    let mut mixed = helpcode_fixture(mixed_root.path(), extra, "");
    mixed.scheme = SchemeType::Wubi as u8;
    mixed.wubi_mixed_pinyin = true;
    let mut session = Session::new(&mixed).unwrap();
    type_text(&mut session, b"nihao");
    let view = session.snapshot().unwrap();
    let index = view
        .candidates
        .iter()
        .position(|word| word == "你好")
        .unwrap();
    assert!(view.candidate_annotations[index].contains("wqvb"));

    let native_root = tempfile::tempdir().unwrap();
    let mut native = helpcode_fixture(native_root.path(), extra, "");
    native.scheme = SchemeType::Wubi as u8;
    let mut session = Session::new(&native).unwrap();
    type_text(&mut session, b"wq");
    let view = session.snapshot().unwrap();
    let index = view
        .candidates
        .iter()
        .position(|word| word == "你好")
        .unwrap();
    assert!(view.candidate_annotations[index].contains("wqvb"));
}

/// #10790：「候选显示剩余编码」关掉后，宿主在没有剩余编码时退回显示引擎注释，引擎不能再给五笔原生候选附完整五笔码；候选的 `code` 字段不受影响。混输拼音的候选照旧附码，那是用拼音查五笔码。
#[test]
fn wubi_reverse_codes_are_left_out_when_the_code_hint_is_off() {
    let extra = "INSERT INTO wubi86 VALUES('wqvb','你好',300);";

    let native_root = tempfile::tempdir().unwrap();
    let mut native = helpcode_fixture(native_root.path(), extra, "");
    native.scheme = SchemeType::Wubi as u8;
    native.wubi_reverse_code = false;
    let mut session = Session::new(&native).unwrap();
    type_text(&mut session, b"wq");
    let view = session.snapshot().unwrap();
    let index = view
        .candidates
        .iter()
        .position(|word| word == "你好")
        .unwrap();
    assert!(
        !view.candidate_annotations[index].contains("wqvb"),
        "{:?}",
        view.candidate_annotations
    );
    // 宿主打开开关时还要靠它算剩余编码。
    assert_eq!(view.candidate_codes[index], "wqvb");

    // 混输拼音的候选照旧附：混输打开时没有 `z` 反查，打拼音看编码是打字时唯一的查码路径（#6789）。
    let mixed_root = tempfile::tempdir().unwrap();
    let mut mixed = helpcode_fixture(mixed_root.path(), extra, "");
    mixed.scheme = SchemeType::Wubi as u8;
    mixed.wubi_mixed_pinyin = true;
    mixed.wubi_reverse_code = false;
    let mut session = Session::new(&mixed).unwrap();
    type_text(&mut session, b"nihao");
    let view = session.snapshot().unwrap();
    let index = view
        .candidates
        .iter()
        .position(|word| word == "你好")
        .unwrap();
    assert_ne!(view.candidate_codes[index], "wqvb", "应是拼音候选");
    assert!(
        view.candidate_annotations[index].contains("wqvb"),
        "{:?}",
        view.candidate_annotations
    );
}

/// 混输的同一页里既有五笔原生候选也有拼音候选时，开关关掉只去掉前者的编码。
#[test]
fn the_code_hint_off_strips_only_native_wubi_codes_on_a_mixed_page() {
    let root = tempfile::tempdir().unwrap();
    let extra = format!("{PINYIN_LOOKUP_SQL} INSERT INTO wubi86 VALUES('nigg','恒',100);");
    let mut options = helpcode_fixture(root.path(), &extra, "");
    options.scheme = SchemeType::Wubi as u8;
    options.wubi_mixed_pinyin = true;
    options.show_helpcode = false;
    options.wubi_reverse_code = false;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"ni");
    let view = session.snapshot().unwrap();
    assert!(!view.answered_by_pinyin_fallback);
    let native = annotation_of(&view, "恒");
    assert!(!native.contains("nigg"), "{native}");
    let pinyin = annotation_of(&view, "你");
    assert!(pinyin.contains("wqiy"), "{pinyin}");

    // 开关打开时两种候选都附，出厂行为不变。
    let on_root = tempfile::tempdir().unwrap();
    let mut on = helpcode_fixture(on_root.path(), &extra, "");
    on.scheme = SchemeType::Wubi as u8;
    on.wubi_mixed_pinyin = true;
    on.show_helpcode = false;
    let mut session = Session::new(&on).unwrap();
    type_text(&mut session, b"ni");
    let view = session.snapshot().unwrap();
    assert!(annotation_of(&view, "恒").contains("nigg"));
    assert!(annotation_of(&view, "你").contains("wqiy"));
}

/// `z` 通配查出的五笔候选照旧附完整码：用户不知道 `z` 那一位才用通配，完整码就是答案；码里没有 `z` 时照常不附。
#[test]
fn the_wubi_wildcard_keeps_codes_when_the_code_hint_is_off() {
    let root = tempfile::tempdir().unwrap();
    let mut options = pinyin_lookup_options(root.path());
    options.wubi_z_wildcard = true;
    options.wubi_reverse_code = false;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"wqzb");
    let view = session.snapshot().unwrap();
    assert!(!view.answered_by_pinyin_fallback);
    let annotation = annotation_of(&view, "你好");
    assert!(annotation.contains("wqvb"), "{annotation}");

    let plain_root = tempfile::tempdir().unwrap();
    let mut plain = pinyin_lookup_options(plain_root.path());
    plain.wubi_z_wildcard = true;
    plain.wubi_reverse_code = false;
    let mut session = Session::new(&plain).unwrap();
    type_text(&mut session, b"wqv");
    let view = session.snapshot().unwrap();
    let annotation = annotation_of(&view, "你好");
    assert!(!annotation.contains("wqvb"), "{annotation}");
}

/// `z` 临时拼音反查是用户主动要看编码，「候选显示剩余编码」关掉也照旧附上。
#[test]
fn the_pinyin_lookup_keeps_wubi_codes_when_the_code_hint_is_off() {
    let root = tempfile::tempdir().unwrap();
    let mut options = pinyin_lookup_options(root.path());
    options.wubi_reverse_code = false;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"znihao");
    let view = session.snapshot().unwrap();
    assert!(view.answered_by_pinyin_fallback);
    let annotation = annotation_of(&view, "你好");
    assert!(annotation.contains("wqvb"), "{annotation}");
}

#[test]
fn wubi_reverse_codes_are_looked_up_only_in_the_wubi_scheme() {
    // 宿主只在五笔方案里显示反查编码，所以全拼方案的刷新连查都不查；五笔混输拼音照查。
    let root = tempfile::tempdir().unwrap();
    let mut options = helpcode_fixture(
        root.path(),
        "INSERT INTO wubi86 VALUES('wqvb','你好',300);",
        "",
    );
    options.show_helpcode = false;
    for (scheme, mixed, expected) in [
        (SchemeType::Quanpin, false, None),
        (SchemeType::Wubi, true, Some("wqvb")),
    ] {
        options.scheme = scheme as u8;
        options.wubi_mixed_pinyin = mixed;
        let mut session =
            crate::session::Session::new(super::super::options::session_options(&options).unwrap())
                .unwrap();
        for byte in b"nihao" {
            session.character(*byte, false);
        }
        assert!(session
            .snapshot()
            .candidates
            .iter()
            .any(|item| item.word == "你好"));
        assert_eq!(session.candidate_wubi_code("你好"), expected, "{scheme:?}");
    }
}

#[test]
fn generated_rows_carry_no_helpcode() {
    let root = tempfile::tempdir().unwrap();
    let mut options = helpcode_fixture(root.path(), "", "一=ab\n二=cd\n三=ef\n");
    options.local_expression = true;
    let mut session = Session::new(&options).unwrap();
    session.character(b'V', true).unwrap();
    type_text(&mut session, b"123");
    let view = session.snapshot().unwrap();
    assert_eq!(view.candidates[0], "一百二十三");
    assert!(
        view.candidate_annotations.iter().all(String::is_empty),
        "{:?}",
        view.candidate_annotations
    );
}

#[test]
fn chaizi_rows_show_readings_and_never_a_helpcode() {
    let root = tempfile::tempdir().unwrap();
    // 𢰩（才 子）在 Unihan 里没有读音，𢱆 读 zī；辅助码表给了两者编码，拆字行也不能拿辅助码补上注释或替换读音。
    let mut options = helpcode_fixture(root.path(), "", "𢰩=ab\n𢱆=ab\n焱=cd\n");
    assert!(!options.local_chaizi);
    options.local_chaizi = true;
    let mut session = Session::new(&options).unwrap();
    assert!(session.character(b'C', true).unwrap().handled);
    type_text(&mut session, b"caizi");
    let view = session.snapshot().unwrap();
    assert_eq!(view.local_mode, "chaizi");
    assert_eq!(view.candidates[..2], ["𢰩".to_owned(), "𢱆".to_owned()]);
    assert_eq!(
        view.candidate_annotations[..2],
        ["".to_owned(), "zī".to_owned()]
    );
    session.command(Command::Cancel).unwrap();
    session.character(b'C', true).unwrap();
    type_text(&mut session, b"huohuohuo");
    let view = session.snapshot().unwrap();
    assert_eq!(view.candidates[0], "焱");
    assert_eq!(view.candidate_annotations[0], "yàn");
}

#[test]
fn z_opens_a_pinyin_lookup_annotated_with_wubi_codes() {
    let root = tempfile::tempdir().unwrap();
    let options = pinyin_lookup_options(root.path());
    let mut session = Session::new(&options).unwrap();
    for character in b"znihao" {
        assert!(session.character(*character, false).unwrap().handled);
    }
    let view = session.snapshot().unwrap();
    assert_eq!(view.preedit, "znihao");
    assert_eq!(view.local_mode, "none");
    // 反查只出拼音候选，不查五笔码表。
    assert!(view.answered_by_pinyin_fallback);
    assert!(!view.wubi_unique_four_code);
    assert!(annotation_of(&view, "你好").contains("wqvb"));
    // 单字显示全码，不是简码。
    let single = annotation_of(&view, "你");
    assert!(single.contains("wqiy"), "{single}");
    assert!(!single.split(' ').any(|code| code == "wq"), "{single}");
}

#[test]
fn the_pinyin_lookup_is_entered_and_left_without_touching_wubi_codes() {
    let root = tempfile::tempdir().unwrap();
    let options = pinyin_lookup_options(root.path());
    let mut session = Session::new(&options).unwrap();

    // 只打 `z`：进入反查，还没有拼音，也就没有候选。
    assert!(session.character(b'z', false).unwrap().handled);
    let view = session.snapshot().unwrap();
    assert_eq!(view.preedit, "z");
    assert!(view.candidates.is_empty());
    // 退格删掉 `z` 就离开反查。
    assert!(session.command(Command::Backspace).unwrap().handled);
    assert_eq!(session.snapshot().unwrap().preedit, "");

    // 单独的 `z` 回车什么也不上屏；没有候选时选词上屏的是拼音，不带 `z`。
    type_text(&mut session, b"z");
    assert_eq!(session.command(Command::CommitRaw).unwrap().commit, "");
    assert_eq!(session.snapshot().unwrap().preedit, "");
    type_text(&mut session, b"zq");
    assert!(session.snapshot().unwrap().candidates.is_empty());
    assert_eq!(session.finish(0).unwrap().commit, "q");
    assert_eq!(session.snapshot().unwrap().preedit, "");

    // 离开后照常是五笔码。
    type_text(&mut session, b"wqvb");
    let view = session.snapshot().unwrap();
    assert_eq!(view.candidates.first().map(String::as_str), Some("你好"));
    assert!(!view.answered_by_pinyin_fallback);
    session.command(Command::Cancel).unwrap();

    // 取消同样结束反查，下一个码不受影响；五笔码中间的 `z` 仍交回宿主。
    type_text(&mut session, b"zni");
    session.command(Command::Cancel).unwrap();
    type_text(&mut session, b"wq");
    assert!(!session.character(b'z', false).unwrap().handled);
    assert_eq!(session.snapshot().unwrap().preedit, "wq");
}

#[test]
fn a_mixed_pinyin_session_has_no_z_lookup() {
    let root = tempfile::tempdir().unwrap();
    let mut options = pinyin_lookup_options(root.path());
    options.wubi_mixed_pinyin = true;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"znihao");
    // 混输里 `z` 是拼音字母：`znihao` 不是一个拼音，没有 `你好`。
    let view = session.snapshot().unwrap();
    assert!(!view.candidates.iter().any(|word| word == "你好"));
}

#[test]
fn committing_from_the_pinyin_lookup_keeps_the_rest_in_the_lookup() {
    let root = tempfile::tempdir().unwrap();
    let options = pinyin_lookup_options(root.path());
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"znihao");
    let view = session.snapshot().unwrap();
    let index = view
        .candidates
        .iter()
        .position(|word| word == "你")
        .unwrap();
    let result = session.select(index).unwrap();
    assert_eq!(result.commit, "你");
    // 剩下的 `hao` 仍是反查，不会被当成五笔码 `hao`。
    let view = session.snapshot().unwrap();
    assert_eq!(view.preedit, "zhao");
    assert!(annotation_of(&view, "好").contains("vbg"));
    let index = view
        .candidates
        .iter()
        .position(|word| word == "好")
        .unwrap();
    assert_eq!(session.select(index).unwrap().commit, "好");
    assert_eq!(session.snapshot().unwrap().preedit, "");

    // 回车上屏的是拼音本身，引导键 `z` 不上屏。
    type_text(&mut session, b"zhello");
    let result = session.command(Command::CommitRaw).unwrap();
    assert_eq!(result.commit, "hello");
}

#[test]
fn a_multi_pick_in_the_pinyin_lookup_creates_no_phrase() {
    // `你号` 不在码表里：分两次选出它时，打开学习的会话会把它当新词写进拼音词库。
    let phrase_options = |root: &Path, mixed_pinyin: bool| {
        let mut options = pinyin_lookup_options(root);
        for directory in [&options.resources, &options.dictionaries] {
            Connection::open(Path::new(directory).join("msime-pinyin.db"))
                .unwrap()
                .execute("INSERT INTO tbl_1_h VALUES('hao','h','号',50)", [])
                .unwrap();
        }
        options.learning = true;
        options.wubi_mixed_pinyin = mixed_pinyin;
        options
    };
    let pick_in_two = |options: &EngineOptions, typed: &[u8]| {
        let mut session = Session::new(options).unwrap();
        type_text(&mut session, typed);
        for word in ["你", "号"] {
            let view = session.snapshot().unwrap();
            let index = view
                .candidates
                .iter()
                .position(|candidate| candidate == word)
                .unwrap_or_else(|| panic!("{word} missing from {:?}", view.candidates));
            assert_eq!(session.select(index).unwrap().commit, word);
        }
        assert_eq!(session.snapshot().unwrap().preedit, "");
    };
    let created_rows = |options: &EngineOptions| -> i64 {
        let path = Path::new(&options.user_data).join("msime_user.db");
        if !path.exists() {
            return 0;
        }
        Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT count(*) FROM user_dictionary_operations WHERE value='你号' AND user_inserted=1",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0)
    };

    let root = tempfile::tempdir().unwrap();
    let options = phrase_options(root.path(), false);
    pick_in_two(&options, b"znihao");
    assert_eq!(created_rows(&options), 0);

    // 对照：混输里同样分两次选，会造出 `你号`，说明上面的零是反查没有造词，而不是这条路径走不到。
    let control_root = tempfile::tempdir().unwrap();
    let control = phrase_options(control_root.path(), true);
    pick_in_two(&control, b"nihao");
    assert_eq!(created_rows(&control), 1);
}

#[test]
fn hidden_helpcode_snapshot_does_not_recompute_annotations() {
    let root = tempfile::tempdir().unwrap();
    let mut options = helpcode_fixture(root.path(), "", "你=ab\n好=cd\n拟=ef\n");
    options.show_helpcode = false;
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"nihao");
    let (snapshot, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.snapshot().unwrap());
    eprintln!("隐藏辅助码快照分配: {allocations}");
    // 邮箱入口 `@` 及追加的字面符号各占一次分配。
    assert!(
        allocations <= 34,
        "隐藏辅助码重复构造分配了 {allocations} 次"
    );
    assert!(!snapshot.candidates.is_empty());
}
