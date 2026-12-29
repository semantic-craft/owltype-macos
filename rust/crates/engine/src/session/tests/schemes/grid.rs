use super::*;

#[test]
fn next_word_prediction_works_after_shuangpin_and_nine_key_selection() {
    let fixture = prediction_fixture();
    for grid in [false, true] {
        let mut session = fixture.session_with(|options| {
            options.next_word_prediction = true;
            if !grid {
                options.scheme = SchemeType::Shuangpin;
            }
        });
        if grid {
            session.set_nine_key_enabled(true);
        }
        type_text(&mut session, if grid { "244" } else { "ii" });
        select_word(&mut session, "吃");
        assert!(session.snapshot().prediction);
        assert!(session
            .snapshot()
            .candidates
            .iter()
            .any(|row| row.word == "饭"));
    }
}

#[test]
fn next_word_prediction_works_after_letter_grid_selection() {
    let fixture = prediction_fixture();
    for grid in [KeyGrid::FourteenKey, KeyGrid::EighteenKey] {
        let mut session = fixture.session_with(|options| options.next_word_prediction = true);
        session.set_key_grid(Some(grid));
        for value in b"chi" {
            assert!(session.grid_key(*value).handled);
        }
        assert_eq!(
            select_word(&mut session, "吃").commit.as_deref(),
            Some("吃")
        );
        assert!(session.snapshot().prediction);
        assert!(session.snapshot_for_host(false).prediction);
        assert_eq!(
            select_word(&mut session, "饭").commit.as_deref(),
            Some("饭")
        );
    }
}

#[test]
fn clearing_online_source_during_nine_key_mode_drops_cached_rows() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',100),('ni','n','拟',90);",
    );
    let mut session = fixture.session();
    type_text(&mut session, "ni");
    let query = session.online_query().expect("a quanpin query");
    assert!(session.apply_online_candidate(&query, "云候选", CandidateSource::CloudSuggestion));
    session.command(Command::Cancel);

    session.set_nine_key_enabled(true);
    assert!(session.character(b'6', false).handled);
    session.clear_online_candidates(CandidateSource::CloudSuggestion);
    session.set_nine_key_enabled(false);
    type_text(&mut session, "ni");
    assert!(!words(&session).contains(&"云候选".to_owned()));
}

#[test]
fn repeated_dedicated_english_preserves_chinese_grid_composition() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for grid in [KeyGrid::NineKey, KeyGrid::FourteenKey] {
        let mut session = fixture.session();
        session.set_key_grid(Some(grid));
        if grid == KeyGrid::FourteenKey {
            assert!(session.grid_key(b'n').handled);
            assert!(session.grid_key(b'i').handled);
        } else {
            type_text(&mut session, "64");
        }
        assert!(session.grid_composing());
        let before = session.snapshot();
        assert!(!before.candidates.is_empty());

        session.set_dedicated_english(false);

        assert_eq!(session.snapshot(), before, "{grid:?}");
        assert_eq!(
            session.select(0).commit,
            Some(before.candidates[0].word.to_string())
        );
    }
}

#[test]
fn fourteen_key_shuangpin_separates_touch_groups_from_hardware_letters() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
    });
    let table = crate::nine_key_shuangpin::resolve_fourteen_key_shuangpin(
        ShuangpinProfileKind::Xiaohe,
        None,
    )
    .unwrap();
    session.set_key_grid(Some(KeyGrid::FourteenKeyShuangpin(table)));
    type_text(&mut session, "nihc");
    assert!(!session.grid_composing());
    assert!(!session.grid_key(b'n').handled);
    assert_eq!(
        select_word(&mut session, "你好").commit.as_deref(),
        Some("你好")
    );
    for key in *b"nihc" {
        assert!(session.grid_key(key).handled);
    }
    assert!(session.grid_composing());
    assert_eq!(session.snapshot().editing_text, "bugc");
    assert_eq!(session.snapshot().scheme, SchemeType::Shuangpin);
    assert!(!session.character(b'q', false).handled);
    assert!(words(&session).contains(&"你好".to_owned()));
    assert_eq!(
        select_word(&mut session, "你好").commit.as_deref(),
        Some("你好")
    );
    session.set_dedicated_english(true);
    assert!(!session.grid_key(b'n').handled);
    session.set_dedicated_english(false);
    assert!(session.grid_key(b'n').handled);
    session.command(Command::Cancel);
    let mut quanpin = fixture.session();
    quanpin.set_key_grid(Some(KeyGrid::FourteenKeyShuangpin(table)));
    assert!(!quanpin.grid_key(b'n').handled);
}

/// 横滑的确定字母保留在同一组码串；点按仍可与它交替。14 键和 18 键双拼相同；全拼网格见 `tests/grid_exact.rs`。
#[test]
fn letter_shuangpin_exact_letters_constrain_the_current_grid() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (grid, layout, i_group, h_group) in xiaohe_letter_grids() {
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
        });
        session.set_key_grid(Some(grid));
        // 两种网格的 b 与 n 都在 BN 键上。
        for key in [b'b', i_group] {
            assert!(session.grid_key(key).handled, "{layout}");
        }
        let ambiguous = session.snapshot().nine_key_spellings;
        assert!(
            ambiguous.iter().any(|s| s == "bi") && ambiguous.iter().any(|s| s == "ni"),
            "{layout} {ambiguous:?}"
        );
        session.command(Command::Cancel);

        assert!(session.grid_key(b'N').handled, "{layout}双拼应接收精确字母");
        assert!(session.grid_key(i_group).handled, "{layout}");
        let exact = session.snapshot();
        assert_eq!(exact.editing_text, text(&[b'N', i_group]), "{layout}");
        assert!(
            exact.nine_key_spellings.iter().any(|s| s == "ni"),
            "{layout}"
        );
        assert!(
            !exact.nine_key_spellings.iter().any(|s| s == "bi"),
            "{layout}"
        );
        assert_eq!(
            exact
                .nine_key_spellings
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            exact.nine_key_spellings.len(),
            "{layout}"
        );
        for key in [h_group, b'C'] {
            assert!(session.grid_key(key).handled, "{layout}");
        }
        assert_eq!(
            select_word(&mut session, "你好").commit.as_deref(),
            Some("你好"),
            "{layout}"
        );

        // 中间编辑仍在精确网格中；退格只删除当前位置之前的一位。
        for key in [b'N', i_group] {
            assert!(session.grid_key(key).handled, "{layout}");
        }
        session.command(Command::MoveLeft);
        assert!(session.grid_key(b'H').handled, "{layout}");
        assert_eq!(
            session.snapshot().editing_text,
            text(&[b'N', b'H', i_group]),
            "{layout}"
        );
        session.command(Command::Backspace);
        assert_eq!(
            session.snapshot().editing_text,
            text(&[b'N', i_group]),
            "{layout}"
        );
        session.command(Command::DeleteForward);
        assert_eq!(session.snapshot().editing_text, "N", "{layout}");
        assert!(session.grid_key(b'I').handled, "{layout}");
        assert_eq!(session.snapshot().editing_text, "NI", "{layout}");
        let ni = session
            .snapshot()
            .nine_key_spellings
            .iter()
            .position(|s| s == "ni")
            .unwrap();
        assert!(session.choose_nine_key_spelling(ni).handled, "{layout}");
        assert_eq!(session.snapshot().nine_key_reading, "ni", "{layout}");
        session.command(Command::Backspace);
        assert_eq!(session.snapshot().editing_text, "NI", "{layout}");
        assert!(
            !session
                .snapshot()
                .nine_key_spellings
                .iter()
                .any(|s| s == "bi"),
            "{layout}"
        );
        session.command(Command::Cancel);
        assert!(session.character(b'n', false).handled, "{layout}");
        assert!(!session.grid_composing(), "{layout}");
        assert!(!session.grid_key(b'I').handled, "{layout}");
        assert_eq!(session.snapshot().editing_text, "n", "{layout}");
        session.command(Command::Cancel);
        session.set_dedicated_english(true);
        assert!(!session.grid_key(b'N').handled, "{layout}");
    }
}

/// 14 键：组码只从 `grid_key` 进九宫格，组里任一字母都归成首字母；硬件键盘的字母照常走全拼，九宫格组字中不处理。
#[test]
fn fourteen_key_letters_enter_the_grid_only_through_grid_key() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    session.set_key_grid(Some(KeyGrid::FourteenKey));
    assert!(session.character(b'q', false).handled);
    assert!(!session.nine_key.active());
    assert_eq!(session.snapshot().editing_text, "q");
    // 26 键正在组字：`grid_key` 不处理，状态不变。
    assert!(!session.grid_key(b'n').handled);
    assert_eq!(session.snapshot().editing_text, "q");
    session.command(Command::Cancel);

    for letter in *b"nihao" {
        assert!(session.grid_key(letter).handled);
    }
    assert!(session.nine_key.active());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, "bugao");
    let candidates = words(&session);
    assert!(candidates.contains(&"你好".to_owned()) && candidates.contains(&"不好".to_owned()));
    // 九宫格组字中硬件字母和数字都不处理，`'` 切分。
    assert!(!session.character(b'h', false).handled);
    assert!(!session.character(b'6', false).handled);
    assert!(!session.grid_key(b'1').handled);
    assert!(!session.grid_key(b';').handled);
    assert_eq!(session.snapshot().editing_text, "bugao");
    session.command(Command::Cancel);

    // 九键下数字进九宫格，`grid_key` 不处理。
    session.set_key_grid(Some(KeyGrid::NineKey));
    assert!(!session.grid_key(b'n').handled);
    assert!(session.character(b'6', false).handled);
    assert!(session.nine_key.active());
    session.command(Command::Cancel);

    // 专用英文画全键盘，`grid_key` 不处理；14 键不打开英文九键。
    session.set_key_grid(Some(KeyGrid::FourteenKey));
    session.set_dedicated_english(true);
    assert!(!session.grid_key(b'o').handled);
    assert!(!session.nine_key.active());
    session.set_dedicated_english(false);

    // 全拼以外的方案没有 14 键。
    session.switch_scheme(SchemeType::Shuangpin).unwrap();
    assert!(!session.grid_key(b'o').handled);
    session.switch_scheme(SchemeType::Quanpin).unwrap();
    assert!(session.grid_key(b'o').handled);
    session.command(Command::Cancel);

    session.set_key_grid(None);
    assert!(!session.grid_key(b'o').handled);
    session.character(b'6', false);
    assert!(!session.nine_key.active());
}

/// 九宫格打出关键词的数字（`7474` 是 riqi，`75` 是 sj 的简拼）时同样接在词后面，选中后吃掉全部数字。
#[test]
fn nine_key_digits_of_a_keyword_add_date_time_rows() {
    let fixture = Fixture::new(INLINE_DATE_TIME_FIXTURE);
    let mut session = fixture.session();
    TestClock::install(&mut session);
    session.set_nine_key_enabled(true);

    type_text(&mut session, "7474");
    let rows = words(&session);
    let at = rows.iter().position(|word| word == "日期").expect("日期");
    assert_eq!(
        rows[at + 1..at + 4],
        ["2026年8月9日", "2026-08-09", "2026年8月9日 星期日"]
    );
    assert!(rows.contains(&"脾气".to_owned()));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.candidates[at + 1].pinyin, "7474");
    assert_eq!(
        snapshot.candidates[at + 1].source,
        CandidateSource::Generated
    );
    let result = session.select(at + 1);
    assert_eq!(result.commit.as_deref(), Some("2026年8月9日"));
    assert!(session.snapshot().candidates.is_empty());

    type_text(&mut session, "75");
    let rows = words(&session);
    let at = rows.iter().position(|word| word == "时间").expect("时间");
    assert_eq!(rows[at + 1], "14:30");
    session.command(Command::Cancel);

    // `74` 是 ri 也是 pi，不是关键词。
    type_text(&mut session, "74");
    assert!(!words(&session).iter().any(|word| word.contains("2026")));
}

/// #6059：`SessionOptions` 的句子联想设置同样交给九宫格，关掉词网格时 26 键和九宫格都不出整句行，打开整句备选时两边都交回全部读法。
#[test]
fn nine_key_follows_the_sentence_options_like_the_full_keyboard() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_m VALUES('mi','m','米',100);\
CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_h VALUES('hao','h','好',100),('hao','h','号',50);",
    );
    let sentences = |session: &Session| -> Vec<String> {
        session
            .snapshot()
            .candidates
            .into_iter()
            .filter(|item| item.source == CandidateSource::Generated && item.sentence_association)
            .map(|item| item.word.into_string())
            .collect()
    };
    let cases = |session: &mut Session, expected: &[&str]| {
        for nine_key in [false, true] {
            session.set_nine_key_enabled(nine_key);
            type_text(session, if nine_key { "64426" } else { "mihao" });
            assert_eq!(sentences(session), expected, "nine key: {nine_key}");
            session.command(Command::Cancel);
        }
    };
    cases(&mut fixture.session(), &["米好"]);
    cases(
        &mut fixture.session_with(|options| options.sentence_association.word_lattice = false),
        &[],
    );
    cases(
        &mut fixture.session_with(|options| options.sentence_alternatives = true),
        &["米好", "米号"],
    );
}

/// 九宫格选中整句时存词的音节上限与全拼键盘相同（#5640）。
#[test]
fn nine_key_sentence_learning_shares_the_syllable_cap() {
    assert_eq!(
        crate::nine_key::MAX_LEARNED_SENTENCE_SYLLABLES,
        super::super::learning::MAX_LEARNED_SENTENCE_SYLLABLES
    );
}

/// #6185：在 26 键上打过的词，九宫格按首字母分词输入时也排到前面；关掉个人上下文的会话不读模型里早先记下的使用，也就不挪。
#[test]
fn words_typed_on_the_full_keyboard_lead_the_nine_key_initials() {
    let mut main = String::from(
        "CREATE TABLE tbl_1_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_y VALUES('yin','y','因',100);\
CREATE TABLE tbl_1_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_s VALUES('si','s','四',100);\
CREATE TABLE tbl_2_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_y VALUES('yin''si','ys','隐私',10);",
    );
    for index in 0..100 {
        main.push_str(&format!(
            "INSERT INTO tbl_2_y VALUES('ya''qi','yq','压{index}',{});",
            100_000 - index
        ));
    }
    let fixture = Fixture::new(&main);
    let promote = |options: &mut SessionOptions| {
        options.frequency = crate::types::FrequencyAdjustmentOptions {
            mode: crate::types::FrequencyAdjustmentMode::Promote,
            trigger_count: 1,
            linear_step: 1,
        };
    };
    let position_after_typing = |session: &mut Session| {
        type_text(session, "yinsi");
        assert_eq!(select_word(session, "隐私").commit.as_deref(), Some("隐私"));
        session.set_nine_key_enabled(true);
        for key in *b"9'7" {
            session.character(key, false);
        }
        let position = words(session).iter().position(|word| word == "隐私");
        session.command(Command::Cancel);
        session.set_nine_key_enabled(false);
        position
    };
    let mut session = fixture.session_with(promote);
    assert_eq!(position_after_typing(&mut session), Some(4));
    let mut quiet = fixture.session_with(|options| {
        promote(options);
        options.personal_context = false;
    });
    assert_eq!(position_after_typing(&mut quiet), None);
}

/// 九宫格选一个词记进个人上下文模型的次数与全拼键盘显式选词相同（#6185）。
#[test]
fn nine_key_personal_picks_count_like_the_full_keyboard() {
    assert_eq!(
        crate::nine_key::PERSONAL_PICK_TIMES,
        super::super::learning::DICTIONARY_PICK_TIMES
    );
}

/// #5848、#5667、#5907：`SessionOptions::expressive` 同样交给九宫格；26 键和九宫格的 emoji、颜文字都紧跟它描绘的那个词，接不上任何词的排在末尾。
#[test]
fn nine_key_mixes_emoji_and_kaomoji_like_the_full_keyboard() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_m VALUES('mei','m','美',300);\
CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_g VALUES('guo','g','国',300),('gao','g','高',200);\
CREATE TABLE tbl_2_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_m VALUES('mei''guo','mg','美国',1000);\
CREATE TABLE tbl_1_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_j VALUES('ji','j','鸡',300),('ji','j','几',200),('jing','j','警',100);\
CREATE TABLE tbl_2_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_j VALUES('jing''gao','jg','警告',900);\
CREATE TABLE tbl_1_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_l VALUES('li','l','里',500),('li','l','梨',100);",
    );
    Connection::open(fixture.path().join(assets::OTHER_DICTIONARY))
        .and_then(|connection| {
            connection.execute_batch(
                "CREATE TABLE emoji_pinyin(key TEXT,emoji TEXT,sort_order INTEGER);\
INSERT INTO emoji_pinyin VALUES('meiguo','🇺🇸',1893),('meiguobentuwaixiaodaoyu','🇺🇲',1891),('jinggao','⚠️',1433),('ji','🐔',626),('jiqiren','🤖',100),('li','🍐',730),('liwu','🎁',50);\
CREATE TABLE emoji(emoji TEXT PRIMARY KEY,keywords TEXT);\
INSERT INTO emoji VALUES('🇺🇸','美国 美利坚 星条旗'),('🇺🇲','美国本土外小岛屿 flag: u.s. outlying islands'),('⚠️','警告 注意 危险'),('🐔','鸡 鸡头 chicken'),('🤖','机器人 robot'),('🍐','梨 梨子 pear'),('🎁','礼物 gift');\
CREATE TABLE kaomoji(pinyin TEXT,jianpin TEXT,kaomoji TEXT,sort_order INTEGER);\
INSERT INTO kaomoji VALUES('meiguo','mg','(•̀ᴗ•́)و',10),('jinggao','jg','(ﾟДﾟ≡ﾟдﾟ)!?',20);\
CREATE TABLE kaomoji_catalog(kaomoji TEXT PRIMARY KEY,keywords TEXT);\
INSERT INTO kaomoji_catalog VALUES('(•̀ᴗ•́)و','mei guo'),('(ﾟДﾟ≡ﾟдﾟ)!?','jing gao 警告');",
            )
        })
        .expect("fixture msime-others.db");
    let position = |session: &Session, word: &str| {
        words(session)
            .iter()
            .position(|candidate| candidate == word)
            .unwrap_or_else(|| panic!("missing {word} in {:?}", words(session)))
    };
    // 每一项：26 键的输入、九宫格的数字、词、紧跟它的 emoji。
    let cases = [
        ("meiguo", "634486", "美国", "🇺🇸"),
        ("jinggao", "5464426", "警告", "⚠️"),
        ("ji", "54", "鸡", "🐔"),
        ("li", "54", "梨", "🍐"),
    ];
    let mut session = fixture.session_with(|options| {
        options.expressive.emoji_candidates = true;
        options.expressive.kaomoji_candidates = true;
    });
    for nine_key in [false, true] {
        session.set_nine_key_enabled(nine_key);
        for (letters, digits, word, emoji) in cases {
            type_text(&mut session, if nine_key { digits } else { letters });
            let at = position(&session, word);
            assert!(at > 0 || word == words(&session)[0]);
            assert_eq!(position(&session, emoji), at + 1, "{nine_key} {word}");
            assert_eq!(
                session.snapshot().candidates[at + 1].source,
                CandidateSource::Emoji
            );
            session.command(Command::Cancel);
        }
        // 🇺🇲 画的不是 美国，排在末尾，后面只有接不上的颜文字；警告 的颜文字接在 ⚠️ 后面。
        type_text(&mut session, if nine_key { "634486" } else { "meiguo" });
        let listed = words(&session);
        assert_eq!(listed[listed.len() - 2..], ["🇺🇲", "(•̀ᴗ•́)و"], "{nine_key}");
        session.command(Command::Cancel);
        type_text(&mut session, if nine_key { "5464426" } else { "jinggao" });
        assert_eq!(
            words(&session)[..3],
            ["警告", "⚠️", "(ﾟДﾟ≡ﾟдﾟ)!?"],
            "{nine_key}"
        );
        session.command(Command::Cancel);
    }

    // 默认两个开关都关：九宫格不混入。
    let mut off = fixture.session();
    off.set_nine_key_enabled(true);
    type_text(&mut off, "634486");
    assert!(!off.snapshot().candidates.iter().any(|item| matches!(
        item.source,
        CandidateSource::Emoji | CandidateSource::Kaomoji
    )));
}

/// 相对日期复用普通候选与九键出口，整段提交不留下原始拼写，也不学习生成文字。
#[test]
fn relative_date_keywords_reach_quanpin_and_nine_key_and_commit() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
        INSERT INTO tbl_2_j VALUES('jin''tian','jt','今天',500),('jin''nian','jn','今年',500);\
        CREATE TABLE tbl_2_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
        INSERT INTO tbl_2_z VALUES('zuo''tian','zt','昨天',500);\
        CREATE TABLE tbl_2_q(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
        INSERT INTO tbl_2_q VALUES('qian''tian','qt','前天',500),('qu''nian','qn','去年',500);\
        CREATE TABLE tbl_2_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
        INSERT INTO tbl_2_m VALUES('ming''tian','mt','明天',500),('ming''nian','mn','明年',500);\
        CREATE TABLE tbl_2_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
        INSERT INTO tbl_2_h VALUES('hou''tian','ht','后天',500),('hou''nian','hn','后年',500);\
        CREATE TABLE tbl_2_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
        INSERT INTO tbl_2_l VALUES('lai''nian','ln','来年',500);\
        CREATE TABLE tbl_2_r(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
        INSERT INTO tbl_2_r VALUES('ri''qi','rq','日期',500);",
    );
    let cases = [
        ("riqi", "日期", "今天(8月9日 星期日)"),
        ("jintian", "今天", "今天(8月9日 星期日)"),
        ("zuotian", "昨天", "昨天(8月8日 星期六)"),
        ("qiantian", "前天", "前天(8月7日 星期五)"),
        ("mingtian", "明天", "明天(8月10日 星期一)"),
        ("houtian", "后天", "后天(8月11日 星期二)"),
        ("mingnian", "明年", "明年(2027年)"),
        ("qunian", "去年", "去年(2025年)"),
        ("jinnian", "今年", "今年(2026年)"),
        ("lainian", "来年", "来年(2027年)"),
        ("hounian", "后年", "后年(2028年)"),
    ];
    for nine_key in [false, true] {
        let mut session = fixture.session_with(|options| options.learning = true);
        TestClock::install(&mut session);
        session.set_nine_key_enabled(nine_key);
        for (keyword, anchor, expected) in cases {
            let typed: String = if nine_key {
                keyword
                    .bytes()
                    .map(|letter| match letter {
                        b'a'..=b'c' => '2',
                        b'd'..=b'f' => '3',
                        b'g'..=b'i' => '4',
                        b'j'..=b'l' => '5',
                        b'm'..=b'o' => '6',
                        b'p'..=b's' => '7',
                        b't'..=b'v' => '8',
                        _ => '9',
                    })
                    .collect()
            } else {
                keyword.to_owned()
            };
            type_text(&mut session, &typed);
            let rows = words(&session);
            assert!(
                rows.contains(&anchor.to_owned()),
                "{nine_key} {keyword}: {rows:?}"
            );
            assert!(
                rows.contains(&expected.to_owned()),
                "{nine_key} {keyword}: {rows:?}"
            );
            if !nine_key && keyword == "jintian" {
                assert!(select_word(&mut session, "📅日期").commit.is_none());
                assert!(words(&session).contains(&expected.to_owned()));
                assert_eq!(words(&session).len(), 20);
            }
            assert_eq!(
                select_word(&mut session, expected).commit.as_deref(),
                Some(expected)
            );
            assert!(session.snapshot().editing_text.is_empty());
            assert!(session.snapshot().candidates.is_empty());
        }
        assert_eq!(
            count(
                &fixture.journal(),
                "SELECT count(*) FROM user_dictionary_operations"
            ),
            0
        );
    }
    let mut disabled = fixture.session_with(|options| options.local_modes.date_time_inline = false);
    TestClock::install(&mut disabled);
    type_text(&mut disabled, "jintian");
    assert!(!words(&disabled)
        .iter()
        .any(|word| word.contains("2026") || word.contains('(')));
}

/// 十八键的两个字母都参与全拼解码；实体字母仍走确定拼写，组码本身不作为文字上屏。
#[test]
fn eighteen_key_uses_ambiguous_groups_and_preserves_exact_hardware_input() {
    let sql = format!(
        "{QUANPIN_FIXTURE}
        CREATE TABLE tbl_1_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);
        INSERT INTO tbl_1_b VALUES('bo','b','波',150);
        INSERT INTO tbl_2_b VALUES('bo''hao','bh','波好',150);"
    );
    let fixture = Fixture::new(&sql);
    let mut session = fixture.session();
    session.set_key_grid(Some(KeyGrid::EighteenKey));
    type_text(&mut session, "nihao");
    assert_eq!(session.snapshot().editing_text, "nihao");
    assert!(!words(&session).contains(&"波好".into()));
    assert!(!session.grid_key(b'n').handled);
    session.command(Command::Cancel);

    for letter in b"nihao" {
        assert!(session.grid_key(*letter).handled);
    }
    assert_eq!(session.snapshot().editing_text, "bihai");
    let ambiguous = words(&session);
    assert!(ambiguous.contains(&"你好".into()), "{ambiguous:?}");
    assert!(ambiguous.contains(&"波好".into()), "{ambiguous:?}");
    assert!(!session.grid_key(b'1').handled);
    assert!(!session.grid_key(b';').handled);
    assert_eq!(
        select_word(&mut session, "波好").commit.as_deref(),
        Some("波好")
    );

    for letter in b"ni" {
        assert!(session.grid_key(*letter).handled);
    }
    let spelling = session
        .snapshot()
        .nine_key_spellings
        .iter()
        .position(|item| item == "ni")
        .unwrap();
    assert!(session.choose_nine_key_spelling(spelling).handled);
    for letter in b"hao" {
        assert!(session.grid_key(*letter).handled);
    }
    assert!(!words(&session).contains(&"波好".into()));
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().editing_text, "biha");
    assert!(session.grid_key(b'o').handled);
    let expected = session.snapshot().candidates[0].word.clone();
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some(expected.as_str())
    );
    assert!(session.snapshot().editing_text.is_empty());
    session.set_dedicated_english(true);
    assert!(!session.grid_key(b'n').handled);
}
