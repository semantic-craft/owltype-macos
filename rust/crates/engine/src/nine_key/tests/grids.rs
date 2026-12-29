use super::*;

// ---- 全拼归组键盘：同一套解码替换码表，与键盘有关的判断按三种网格分别检查 ----

const GRIDS: [KeyGrid; 3] = [KeyGrid::NineKey, KeyGrid::FourteenKey, KeyGrid::EighteenKey];

/// 14 键的词库：nihao 和 buhao、xi'an 和 xian 在 14 键上是同一串组码。
const FOURTEEN_FIXTURE: &str = "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_n VALUES('ni','n','你',100);CREATE TABLE tbl_1_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_b VALUES('bu','b','不',90);CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_h VALUES('hao','h','好',100);CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',1000);CREATE TABLE tbl_2_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_b VALUES('bu''hao','bh','不好',500);CREATE TABLE tbl_1_x(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_x VALUES('xi','x','西',100),('xian','x','先',300);CREATE TABLE tbl_1_a(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_a VALUES('an','a','安',100);CREATE TABLE tbl_2_x(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_x VALUES('xi''an','xa','西安',800);CREATE TABLE tbl_1_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_s VALUES('shi','s','是',1000),('shu','s','书',500);";

fn fourteen_key_session(paths: &RuntimePaths, english: EnglishInputOptions) -> NineKeySession {
    let mut session = open(paths, false, english);
    session.set_grid(KeyGrid::FourteenKey);
    session
}

#[test]
fn grid_codes_come_from_the_printed_keys() {
    for grid in GRIDS {
        // 每个字母恰好印在一个键上，它的组码就是那个键。
        let mut derived = [0u8; 26];
        let codes: Vec<u8> = match grid {
            KeyGrid::NineKey => (b'2'..=b'9').collect(),
            KeyGrid::FourteenKey => FOURTEEN_KEY_GROUPS
                .iter()
                .map(|group| group.as_bytes()[0])
                .collect(),
            KeyGrid::EighteenKey => EIGHTEEN_KEY_GROUPS
                .iter()
                .map(|group| group.as_bytes()[0])
                .collect(),
            KeyGrid::NineKeyShuangpin(_)
            | KeyGrid::FourteenKeyShuangpin(_)
            | KeyGrid::EighteenKeyShuangpin(_) => {
                unreachable!("GRIDS 只有按字母归组的键盘")
            }
        };
        for &code in &codes {
            assert!(grid.is_code(code));
            for letter in grid.letters(code).bytes() {
                let slot = &mut derived[usize::from(letter - b'a')];
                assert_eq!(*slot, 0, "{grid:?}: {} on two keys", char::from(letter));
                *slot = code;
            }
        }
        assert_eq!(Some(&derived), grid.keypad(), "{grid:?}");
        for letter in b'a'..=b'z' {
            let code = grid.code_of(letter).unwrap();
            assert!(grid.letters(code).as_bytes().contains(&letter));
        }
        // 九键不收大写；14／18 键全拼的大写是精确字母，见 `grid_exact`。
        let exact = grid != KeyGrid::NineKey;
        assert_eq!(grid.code_of(b'A'), exact.then_some(b'A'));
        assert_eq!(grid.is_code(b'A'), exact);
        assert_eq!(grid.code_of(b'\''), None);
        assert!(!grid.is_code(b'\'') && !grid.is_code(b'1'));
    }
    assert_eq!(FOURTEEN_KEYPAD, b"abcdedggujjlmbooqeatucqztz");
    assert_eq!(KeyGrid::FourteenKey.encode("ni'hao"), "bugao");
    assert_eq!(KeyGrid::FourteenKey.letters(b'l'), "l");
    assert_eq!(KeyGrid::FourteenKey.letters(b'w'), "", "w is not a code");
    assert!(KeyGrid::NineKey.offers_raw_key());
    assert!(!KeyGrid::FourteenKey.offers_raw_key());
}

#[test]
fn syllable_codes_per_grid() {
    for (grid, expected) in [(KeyGrid::NineKey, 218), (KeyGrid::FourteenKey, 314)] {
        let codes: HashSet<String> = intact_pinyin_list()
            .iter()
            .map(|syllable| grid.encode(syllable))
            .collect();
        assert_eq!(intact_pinyin_list().len(), 421);
        assert_eq!(codes.len(), expected, "{grid:?}");
    }
}

#[test]
fn fourteen_key_shares_codes_between_syllables() {
    let grid = KeyGrid::FourteenKey;
    for (code, syllables) in [
        ("bu", ["bi", "bu", "ni", "nu"]),
        ("zu", ["xi", "xu", "zi", "zu"]),
    ] {
        for syllable in syllables {
            assert_eq!(grid.encode(syllable), code, "{syllable}");
        }
    }
    assert_eq!(grid.encode("shi"), grid.encode("shu"));
    // 跨音节的歧义：sha 和 a'ga 是同一串组码。
    assert_eq!(grid.encode("sha"), grid.encode("a'ga"));
    let paths = crate::nine_key::decoding::spelling_table(grid).split_paths(
        "aga",
        &[],
        &SyllablePrior::default(),
    );
    assert!(paths.contains(&path(&["sha"])), "{paths:?}");
    assert!(paths.contains(&path(&["a", "ga"])), "{paths:?}");
    let table = crate::nine_key::decoding::spelling_table(grid);
    let spellings = table.spellings_for("agu", 0, None, &SyllablePrior::default());
    assert!(spellings.contains(&"shi".to_owned()) && spellings.contains(&"shu".to_owned()));
}

#[test]
fn grid_initials_expand_each_key_and_stop_at_keys_without_initials() {
    assert_eq!(
        super::super::candidates::initials_codes(KeyGrid::FourteenKey, "bg", 1024).unwrap(),
        ["bg", "bh", "ng", "nh"]
    );
    // UI 键上的 u、i 都不起头音节，含它的串没有简拼。
    assert!(super::super::candidates::initials_codes(KeyGrid::FourteenKey, "bug", 1024).is_none());
    // 两个字母一键，十个键正好 1024 个码。
    assert_eq!(
        super::super::candidates::initials_codes(KeyGrid::FourteenKey, "qqqqqqqqqq", 1024)
            .unwrap()
            .len(),
        1024
    );
    assert!(
        super::super::candidates::initials_codes(KeyGrid::FourteenKey, "qqqqqqqqqqq", 1024)
            .is_none()
    );
    // 九键的 1 键同样没有字母。
    assert!(super::super::candidates::initials_codes(KeyGrid::NineKey, "61", 1024).is_none());
}

#[test]
fn grid_letter_prefixes_and_english_matches() {
    assert_eq!(
        super::super::english::letter_prefixes(KeyGrid::FourteenKey, "oj", 64),
        ["oj", "ok", "pj", "pk"]
    );
    assert_eq!(
        super::super::english::letter_prefixes(KeyGrid::FourteenKey, "l", 64),
        ["l"]
    );
    assert!(super::super::english::word_matches_digits(
        KeyGrid::FourteenKey,
        "OK",
        "oj"
    ));
    assert!(super::super::english::word_matches_digits(
        KeyGrid::FourteenKey,
        "ok",
        "o"
    ));
    assert!(!super::super::english::word_matches_digits(
        KeyGrid::FourteenKey,
        "ok",
        "ob"
    ));
    assert!(!super::super::english::word_matches_digits(
        KeyGrid::NineKey,
        "ok",
        "oj"
    ));
    assert!(super::keyword_spells_digits(
        KeyGrid::FourteenKey,
        "riqi",
        "euqu"
    ));
    assert!(super::letters_spell_code(KeyGrid::FourteenKey, "ni", "bu"));
    assert!(!super::letters_spell_code(KeyGrid::FourteenKey, "ni", "64"));
}

#[test]
fn fourteen_key_left_column_has_letters_but_no_raw_key() {
    let fixture = fixture_with(FOURTEEN_FIXTURE);
    let mut nine = open(&fixture.paths, false, EnglishInputOptions::default());
    let mut fourteen = fourteen_key_session(&fixture.paths, EnglishInputOptions::default());
    assert!(
        !fourteen.character(b'6').handled,
        "digits are not 14-key codes"
    );
    assert!(
        !fourteen.character(b'w').handled,
        "only the first letter is a code"
    );
    type_digits(&mut nine, "7");
    type_digits(&mut fourteen, "q");
    let spellings = fourteen.snapshot().nine_key_spellings;
    assert_eq!(spellings[spellings.len() - 2..], ["Q", "W"]);
    assert!(!spellings.contains(&"q".to_owned()), "{spellings:?}");
    assert_eq!(
        nine.snapshot()
            .nine_key_spellings
            .last()
            .map(String::as_str),
        Some("7")
    );
    fourteen.command(Command::Cancel);
    // UI 键上的字母都不起头音节：没有字母项，也没有原样上屏项。
    type_digits(&mut fourteen, "u");
    assert!(fourteen.snapshot().nine_key_spellings.is_empty());
    fourteen.command(Command::Cancel);
    // AS GH UI：选择条里有 shi 和 shu。
    type_digits(&mut fourteen, "agu");
    let spellings = fourteen.snapshot().nine_key_spellings;
    assert!(
        spellings.starts_with(&["shi".to_owned(), "shu".to_owned()]),
        "{spellings:?}"
    );
    assert_eq!(words(&fourteen)[..2], ["是", "书"]);
    assert_eq!(fourteen.snapshot().nine_key_reading, "shi");
}

#[test]
fn fourteen_key_types_words_sentences_and_splits() {
    let fixture = fixture_with(FOURTEEN_FIXTURE);
    let mut session = fourteen_key_session(&fixture.paths, EnglishInputOptions::default());
    // 你好：BN UI GH AS OP，与 不好 是同一串组码。
    type_digits(&mut session, "bugao");
    let view = session.snapshot();
    assert_eq!(view.editing_text, "bugao");
    assert_eq!(view.preedit, "bugao");
    assert_eq!(words(&session)[..2], ["你好", "不好"]);
    assert_eq!(view.nine_key_reading, "ni'hao");
    assert_eq!(view.candidates[0].pinyin, "bugao");
    let result = session.select(0);
    assert_eq!(result.commit.as_deref(), Some("你好"));
    assert!(!session.active());

    // 不打切分时 zuab 也是 xian（先）；用分词键切开就是 西安。
    type_digits(&mut session, "zu");
    assert!(session.character(b'\'').handled);
    type_digits(&mut session, "ab");
    assert_eq!(session.snapshot().preedit, "zu'ab");
    assert_eq!(words(&session).first().map(String::as_str), Some("西安"));
    assert_eq!(session.snapshot().nine_key_reading, "xi'an");
    assert!(!words(&session).contains(&"先".to_owned()));
    session.command(Command::Cancel);
    type_digits(&mut session, "zuab");
    assert!(words(&session).contains(&"先".to_owned()));
}

#[test]
fn fourteen_key_locks_undoes_and_backspaces() {
    let fixture = fixture_with(FOURTEEN_FIXTURE);
    let mut session = fourteen_key_session(&fixture.paths, EnglishInputOptions::default());
    type_digits(&mut session, "bu");
    let spellings = session.snapshot().nine_key_spellings;
    let ni = spellings
        .iter()
        .position(|spelling| spelling == "ni")
        .unwrap();
    assert!(session.choose_spelling(ni).handled);
    assert_eq!(session.snapshot().preedit, "ni");
    assert_eq!(words(&session).first().map(String::as_str), Some("你"));
    // 组码全部锁定时退格先撤销锁定。
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "bu");
    assert!(session.locked.is_empty());
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "b");
    // 锁定之后还有没锁定的组码：退格删的是组码。
    type_digits(&mut session, "ugao");
    let spellings = session.snapshot().nine_key_spellings;
    let bu = spellings
        .iter()
        .position(|spelling| spelling == "bu")
        .unwrap();
    assert!(session.choose_spelling(bu).handled);
    assert_eq!(session.snapshot().preedit, "bu'gao");
    assert_eq!(words(&session).first().map(String::as_str), Some("不好"));
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "bu'ga");
    assert_eq!(session.locked, ["bu"]);
    // 选首字母：W 限定下一个音节以 w 开头，退格撤销它。
    session.command(Command::Cancel);
    type_digits(&mut session, "q");
    let spellings = session.snapshot().nine_key_spellings;
    let w = spellings
        .iter()
        .position(|spelling| spelling == "W")
        .unwrap();
    assert!(session.choose_spelling(w).handled);
    assert_eq!(session.snapshot().preedit, "w");
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "q");
}

#[test]
fn fourteen_key_mixes_english_words_and_reads_them() {
    let fixture = fixture_with(FOURTEEN_FIXTURE);
    let mut session = fourteen_key_session(&fixture.paths, mixed());
    // OP JK：拼音读不通，出 ok，读音是这个词覆盖已打键数的字母。
    type_digits(&mut session, "oj");
    assert_eq!(words(&session).first().map(String::as_str), Some("ok"));
    assert_eq!(session.snapshot().nine_key_reading, "ok");
    session.command(Command::Cancel);
    // 英文词比已打的键长时只读已打的那几个：OP LL → ol，首行是 old。
    type_digits(&mut session, "ol");
    assert_eq!(words(&session).first().map(String::as_str), Some("old"));
    assert_eq!(session.snapshot().nine_key_reading, "ol");
    let result = session.select(0);
    assert_eq!(result.commit.as_deref(), Some("old"));
    assert!(!session.active());
}

/// 读音行按首行的来源判定：首行是从拼音读出来的才取它的拼音，14 键下英文首行也有读音。首行给不出读音时，全拼九键上是已按的键切出的拼写（这里的会话不经 `refresh`，没有音节频度，`94` 按字典序是 `xi`），14 键仍为空。
#[test]
fn reading_is_judged_by_where_the_leading_row_came_from() {
    let mut nine = detached();
    nine.digits = "94".into();
    let mut fourteen = detached();
    fourteen.grid = KeyGrid::FourteenKey;
    fourteen.digits = "zu".into();
    let pinyin_sources = [
        CandidateSource::Database,
        CandidateSource::UserDatabase,
        CandidateSource::Generated,
        CandidateSource::Fallback,
        CandidateSource::NeuralKeyboard,
    ];
    for source in pinyin_sources {
        assert_eq!(
            nine.reading_for(Some(&spelled("西", "94", "xi", 1, source))),
            "xi"
        );
        assert_eq!(
            fourteen.reading_for(Some(&spelled("西", "zu", "xi", 1, source))),
            "xi"
        );
        // 日期时间行是 `Generated`，没有规范读音：九键上是按键拼写。
        assert_eq!(
            nine.reading_for(Some(&item("2026年", "94", 1, source))),
            "xi"
        );
    }
    for source in [CandidateSource::Emoji, CandidateSource::Kaomoji] {
        // emoji、颜文字行的 `pinyin` 是全部组码，没有规范读音：九键上是按键拼写，14 键为空。
        assert_eq!(nine.reading_for(Some(&item("😀", "94", 1, source))), "xi");
        assert_eq!(fourteen.reading_for(Some(&item("😀", "zu", 1, source))), "");
    }
    let english = item("xi", "xi", 1, CandidateSource::EnglishDictionary);
    // 英文行：九键和 14 键下都是这个词覆盖已打键数的字母。九键上词对不上已按的键时退回按键拼写。
    assert_eq!(nine.reading_for(Some(&english)), "xi");
    assert_eq!(fourteen.reading_for(Some(&english)), "xi");
    let zi = item("zi", "zi", 1, CandidateSource::EnglishDictionary);
    assert_eq!(nine.reading_for(Some(&zi)), "zi");
    let off_key = item("ok", "ok", 1, CandidateSource::EnglishDictionary);
    assert_eq!(nine.reading_for(Some(&off_key)), "xi");
    let longer = item("Xian", "xian", 1, CandidateSource::EnglishDictionary);
    assert_eq!(fourteen.reading_for(Some(&longer)), "xi");
    assert_eq!(nine.reading_for(Some(&longer)), "xi");
    assert_eq!(nine.reading_for(None), "xi");
    assert_eq!(fourteen.reading_for(None), "");
}

#[test]
fn commit_raw_moves_the_digit_buffer_into_the_result() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    type_digits(&mut session, "64426");

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.command(Command::CommitRaw));
    assert_eq!(result.commit.as_deref(), Some("64426"));
    assert!(!session.active());
    assert_eq!(
        allocations, 0,
        "九键原样上屏复制了数字缓冲：{allocations} 次分配"
    );
}

#[test]
fn switching_grids_ends_the_composition() {
    let fixture = fixture_with(FOURTEEN_FIXTURE);
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    type_digits(&mut session, "64426");
    assert!(!session.sentence_seeds.is_empty());
    session.set_grid(KeyGrid::FourteenKey);
    assert!(!session.active());
    assert!(session.sentence_seeds.is_empty());
    assert!(!session.character(b'6').handled);
    type_digits(&mut session, "bugao");
    assert_eq!(words(&session).first().map(String::as_str), Some("你好"));
}

/// 原样上屏：九键上屏键入的数字；14 键的组码不是用户想写的字母（按「你好」的键是 `bugao`），改为结束组字取首选，锁定的音节照样算数；没有候选时只剩组码。
#[test]
fn fourteen_key_commit_raw_finishes_instead_of_writing_the_codes() {
    let fixture = fixture_with(FOURTEEN_FIXTURE);
    let mut nine = open(&fixture.paths, false, EnglishInputOptions::default());
    type_digits(&mut nine, "64426");
    assert_eq!(
        nine.command(Command::CommitRaw).commit.as_deref(),
        Some("64426")
    );

    let mut session = fourteen_key_session(&fixture.paths, EnglishInputOptions::default());
    type_digits(&mut session, "bugao");
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("你好")
    );
    assert!(!session.active());
    type_digits(&mut session, "bugao");
    assert_eq!(session.finish(999).commit.as_deref(), Some("你好"));
    assert!(!session.active());

    type_digits(&mut session, "bu");
    let bu = session
        .snapshot()
        .nine_key_spellings
        .iter()
        .position(|spelling| spelling == "bu")
        .unwrap();
    assert!(session.choose_spelling(bu).handled);
    type_digits(&mut session, "gao");
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("不好")
    );

    type_digits(&mut session, "qqq");
    assert!(session.snapshot().candidates.is_empty());
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("qqq")
    );
    assert!(!session.active());
}

#[test]
fn eighteen_key_shuangpin_locks_readings_and_finishes_real_pinyin() {
    let fixture = fixture_with(SHUANGPIN_FIXTURE);
    let mut session = open(&fixture.paths, false, mixed());
    let table = crate::nine_key_shuangpin::resolve_eighteen_key_shuangpin(
        crate::ShuangpinProfileKind::Xiaohe,
        None,
    )
    .unwrap();
    session.set_grid(KeyGrid::EighteenKeyShuangpin(table));
    type_digits(&mut session, "bi");
    let choices = session.snapshot().nine_key_spellings;
    assert!(choices.iter().any(|value| value == "ni"), "{choices:?}");
    assert!(choices.iter().any(|value| value == "bi"), "{choices:?}");
    assert!(
        session
            .choose_spelling(spelling_index(&session, "ni"))
            .handled
    );
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().editing_text, "bi");
    assert!(
        session
            .choose_spelling(spelling_index(&session, "ni"))
            .handled
    );
    type_digits(&mut session, "hx");
    assert!(words(&session).contains(&"你好".to_owned()));
    assert_eq!(session.snapshot().nine_key_reading, "ni'hao");
    assert_eq!(session.snapshot().scheme, SchemeType::Shuangpin);
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("你好")
    );
    assert!(!session.active());
}

#[test]
fn fourteen_key_shuangpin_locks_readings_and_finishes_real_pinyin() {
    let fixture = fixture_with(SHUANGPIN_FIXTURE);
    let mut session = open(&fixture.paths, false, mixed());
    let table = crate::nine_key_shuangpin::resolve_fourteen_key_shuangpin(
        crate::ShuangpinProfileKind::Xiaohe,
        None,
    )
    .unwrap();
    session.set_grid(KeyGrid::FourteenKeyShuangpin(table));
    type_digits(&mut session, "bu");
    let choices = session.snapshot().nine_key_spellings;
    assert!(choices.iter().any(|value| value == "ni"), "{choices:?}");
    assert!(choices.iter().any(|value| value == "bu"), "{choices:?}");
    let selected = spelling_index(&session, "ni");
    assert!(session.choose_spelling(selected).handled);
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().editing_text, "bu");
    assert!(
        session
            .choose_spelling(spelling_index(&session, "ni"))
            .handled
    );
    type_digits(&mut session, "gc");
    assert!(words(&session).contains(&"你好".to_owned()));
    assert_eq!(session.snapshot().nine_key_reading, "ni'hao");
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("你好")
    );
    assert!(!session.active());
}

#[test]
fn fourteen_key_shuangpin_queries_semicolon_and_alternate_codes() {
    let fixture = fixture_with("CREATE TABLE tbl_1_q(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_q VALUES('qing','q','青',100);CREATE TABLE tbl_1_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_j VALUES('ju','j','居',100);");
    let mut session = open(&fixture.paths, false, mixed());
    let table = crate::nine_key_shuangpin::resolve_fourteen_key_shuangpin(
        crate::ShuangpinProfileKind::Microsoft,
        None,
    )
    .unwrap();
    session.set_grid(KeyGrid::FourteenKeyShuangpin(table));
    for (code, word) in [("ql", "青"), ("ju", "居"), ("jt", "居")] {
        type_digits(&mut session, code);
        assert!(
            words(&session).contains(&word.to_owned()),
            "{code}: {:?}",
            words(&session)
        );
        assert_eq!(
            session.command(Command::CommitRaw).commit.as_deref(),
            Some(word)
        );
    }
}

#[test]
fn nine_key_shuangpin_types_two_digits_per_syllable() {
    let fixture = fixture_with(SHUANGPIN_FIXTURE);
    let mut session = shuangpin_session(&fixture.paths, NineKeyShuangpinKind::Migala3);
    type_digits(&mut session, "6447");
    let view = session.snapshot();
    assert_eq!(view.editing_text, "6447");
    assert_eq!(words(&session).first().map(String::as_str), Some("你好"));
    assert_eq!(view.nine_key_reading, "ni'hao");
    assert_eq!(view.candidates[0].pinyin, "6447");
    // 混入英文开着也没有英文行：九键双拼的数字不是字母的分组。
    assert!(view
        .candidate_sources
        .iter()
        .all(|source| *source != CandidateSource::EnglishDictionary));
    assert_eq!(session.select(0).commit.as_deref(), Some("你好"));
    assert!(!session.active());

    // 只打了下一个音节的声母那一位：中国 是补全，读音行的 g 是声母。
    type_digits(&mut session, "814");
    assert_eq!(words(&session).first().map(String::as_str), Some("中国"));
    assert_eq!(session.snapshot().nine_key_reading, "zhong'g");
    session.command(Command::Cancel);

    // u 在 0 键：0 也是组码。
    assert!(session.character(b'5').handled);
    assert!(session.character(b'0').handled);
    assert_eq!(words(&session).first().map(String::as_str), Some("路"));
    session.command(Command::Cancel);
    // 米旮旯 2 不用 0 键，0 不是组码。
    let mut migala2 = shuangpin_session(&fixture.paths, NineKeyShuangpinKind::Migala2);
    assert!(!migala2.character(b'0').handled);
    assert!(!migala2.active());
}

#[test]
fn nine_key_shuangpin_shares_codes_and_locks_one_reading() {
    let fixture = fixture_with(SHUANGPIN_FIXTURE);
    let mut session = shuangpin_session(&fixture.paths, NineKeyShuangpinKind::Migala3);
    // 零声母的 安 和 声母加韵母的 班 都是 25。
    type_digits(&mut session, "25");
    let found = words(&session);
    assert!(found.contains(&"安".to_owned()), "{found:?}");
    assert!(found.contains(&"班".to_owned()), "{found:?}");
    let spellings = session.snapshot().nine_key_spellings;
    for spelling in ["an", "ban", "ang", "can"] {
        assert!(spellings.contains(&spelling.to_owned()), "{spellings:?}");
    }
    // 锁定 ban：数字不变，读音只剩 班。
    assert!(
        session
            .choose_spelling(spelling_index(&session, "ban"))
            .handled
    );
    assert_eq!(session.snapshot().preedit, "ban");
    assert_eq!(session.snapshot().editing_text, "25");
    assert_eq!(words(&session), ["班"]);
    // 数字全部锁定时退格撤销锁定。
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "25");
    assert!(session.locked.is_empty());
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "2");

    // 锁定的音节后面还有数字：锁定只占两位，后面的数字照常解。
    session.command(Command::Cancel);
    type_digits(&mut session, "8146");
    assert!(
        session
            .choose_spelling(spelling_index(&session, "zhong"))
            .handled
    );
    assert_eq!(session.snapshot().preedit, "zhong'46");
    assert_eq!(words(&session).first().map(String::as_str), Some("中国"));
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "zhong'4");
    assert_eq!(session.locked, ["zhong"]);
    // 部分上屏：选 中 吃掉两位，剩下的 4 接着组字。
    session.command(Command::Cancel);
    type_digits(&mut session, "8146");
    let zhong = index_of(&session, "中");
    assert_eq!(session.select(zhong).commit.as_deref(), Some("中"));
    assert_eq!(session.snapshot().editing_text, "46");
    assert_eq!(words(&session).first().map(String::as_str), Some("国"));
}

#[test]
fn nine_key_shuangpin_initials_check_the_key_of_each_initial() {
    let fixture = fixture_with(SHUANGPIN_FIXTURE);
    let mut session = shuangpin_session(&fixture.paths, NineKeyShuangpinKind::Migala3);
    // 8 4 当两个声母：zh 在 8，z 在 9，所以 中国 是简拼，走过 不是，哪怕它更重。
    type_digits(&mut session, "84");
    let found = words(&session);
    assert!(found.contains(&"中国".to_owned()), "{found:?}");
    assert!(!found.contains(&"走过".to_owned()), "{found:?}");
    assert_eq!(session.snapshot().nine_key_reading, "z'g");
    session.command(Command::Cancel);
    type_digits(&mut session, "94");
    let found = words(&session);
    assert!(found.contains(&"走过".to_owned()), "{found:?}");
    assert!(!found.contains(&"中国".to_owned()), "{found:?}");
}

#[test]
fn nine_key_shuangpin_splits_and_letters_follow_the_table() {
    let fixture = fixture_with(SHUANGPIN_FIXTURE);
    let mut session = shuangpin_session(&fixture.paths, NineKeyShuangpinKind::Migala3);
    // 切开 8'4：两个声母，不是一个音节。
    assert!(session.character(b'8').handled);
    assert!(session.character(b'\'').handled);
    assert!(session.character(b'4').handled);
    assert_eq!(session.snapshot().preedit, "8'4");
    assert_eq!(words(&session).first().map(String::as_str), Some("中国"));
    session.command(Command::Cancel);
    // 左列的字母是这一位上的声母和零声母音节的首字母；数字本身仍可原样上屏。
    type_digits(&mut session, "2");
    let spellings = session.snapshot().nine_key_spellings;
    for letter in ["A", "B", "C", "E", "O", "2"] {
        assert!(spellings.contains(&letter.to_owned()), "{spellings:?}");
    }
    assert!(
        session
            .choose_spelling(spelling_index(&session, "A"))
            .handled
    );
    assert_eq!(session.snapshot().preedit, "a");
    assert_eq!(words(&session), ["安"]);
    // 原样上屏写的是数字。
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("2")
    );
}

#[test]
fn shuangpin_spelling_reuses_each_grid_after_switching() {
    let profile = crate::nine_key_shuangpin::resolve(NineKeyShuangpinKind::Migala2, None).unwrap();
    let grids = [
        KeyGrid::NineKeyShuangpin(profile),
        KeyGrid::FourteenKeyShuangpin(profile),
        KeyGrid::EighteenKeyShuangpin(profile),
    ];
    let mut session = detached();
    let tables = grids.map(|grid| {
        session.set_grid(grid);
        let table = session.spelling_table();
        assert_eq!(table.grid, grid);
        table
    });
    for (grid, table) in grids.into_iter().zip(tables) {
        session.set_grid(grid);
        assert!(std::ptr::eq(session.spelling_table(), table));
    }
}

#[test]
fn nine_key_shuangpin_does_not_change_the_nine_key_grid() {
    let fixture = fixture_with(SHUANGPIN_FIXTURE);
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64426");
    assert_eq!(words(&session).first().map(String::as_str), Some("你好"));
    // 米旮旯 2 的 ao 在 2 键：你好 是 64 42。
    let mut shuangpin = shuangpin_session(&fixture.paths, NineKeyShuangpinKind::Migala2);
    type_digits(&mut shuangpin, "6442");
    assert_eq!(words(&shuangpin).first().map(String::as_str), Some("你好"));
    assert!(crate::nine_key::decoding::spelling_table(KeyGrid::NineKey).longest_code > 2);
    assert_ne!(KeyGrid::NineKey, shuangpin.grid);
}

#[test]
fn nine_key_shuangpin_words_are_found_by_their_initial_keys() {
    let table = crate::nine_key_shuangpin::resolve(NineKeyShuangpinKind::Migala3, None).unwrap();
    let grid = KeyGrid::NineKeyShuangpin(table);
    // 两个音节不查；三个音节按 8、4、4 三位展开：zh 和 t、s 都在 8 键上，g、h、r 在 4 键上。
    assert_eq!(shuangpin_word_codes(grid, "8146"), None);
    let codes = shuangpin_word_codes(grid, "814643").unwrap();
    assert!(codes.contains(&"zgr".to_owned()));
    assert!(codes.contains(&"tgh".to_owned()));
    assert!(!codes.iter().any(|code| code.starts_with('x')));
    // 中国人 是 81 46 43；张国荣 的 zhang 是 85，声母那几位相同也不算。
    assert!(shuangpin_word_spells(table, "zhong'guo'ren", "814643"));
    assert!(!shuangpin_word_spells(table, "zhang'guo'rong", "814643"));
    // 末尾只打了声母那一位：三个音节的词照样算，四个音节的不算。
    assert!(shuangpin_word_spells(table, "zhong'guo'ren", "81464"));
    assert!(!shuangpin_word_spells(table, "zhong'guo'ren'min", "81464"));
    assert!(!shuangpin_word_spells(table, "zhong'guo", "81464"));
}
