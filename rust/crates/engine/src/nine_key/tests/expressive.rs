use super::*;

// ---- emoji、颜文字混排（#5848） ----

/// 每个音节都有单字，再加上 美国、警告、香蕉 这几个词，让 `634486`、`5464426`、`94264` 都有覆盖整串数字的拼音候选；`54` 是 #5667 截图里的 里 李 鸡 几。
const EXPRESSIVE_MAIN_FIXTURE: &str = "CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_m VALUES('mei','m','美',300);CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_n VALUES('nei','n','内',200);CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_g VALUES('guo','g','国',300),('gao','g','高',200);CREATE TABLE tbl_2_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_m VALUES('mei''guo','mg','美国',1000);CREATE TABLE tbl_1_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_j VALUES('jing','j','警',100),('ji','j','鸡',300),('ji','j','几',200);CREATE TABLE tbl_1_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_l VALUES('li','l','里',500),('li','l','李',400);CREATE TABLE tbl_2_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_j VALUES('jing''gao','jg','警告',900);CREATE TABLE tbl_1_x(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_x VALUES('xian','x','先',300),('xiang','x','香',200),('xi','x','西',250);CREATE TABLE tbl_2_x(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_x VALUES('xiang''jiao','xj','香蕉',800);";

/// 结构与随包 `msime-others.db` 相同的编码表和目录表，🇺🇲、🇺🇸、⚠️、🍌、🐔 的编码、次序和关键词取自随包数据。`警告` 也写成一个 emoji，`meihuo` 也指向 🇺🇸，用来验证与拼音候选重复的、跨读法重复的都只出现一次。
const EXPRESSIVE_OTHERS_FIXTURE: &str = "CREATE TABLE emoji_pinyin(key TEXT,emoji TEXT,sort_order INTEGER);INSERT INTO emoji_pinyin VALUES('meiguo','🇺🇸',1893),('meihuo','🇺🇸',1893),('meiguobentuwaixiaodaoyu','🇺🇲',1891),('jinggao','警告',1),('jinggao','⚠️',1433),('xiangjiao','🍌',725),('ji','🐔',626),('jitou','🐔',626),('laugh','😀',10),('mei','🌸',2000);CREATE TABLE emoji(emoji TEXT PRIMARY KEY,keywords TEXT);INSERT INTO emoji VALUES('🇺🇸','美国 美利坚 美利坚合众国 星条旗 flag: united states'),('🇺🇲','美国本土外小岛屿 flag: u.s. outlying islands'),('⚠️','警告 注意 危险 预警 warning'),('🍌','香蕉 banana'),('🐔','鸡 鸡头 chicken'),('😀','笑脸 laugh'),('🌸','樱花 梅花 Mei');CREATE TABLE kaomoji(pinyin TEXT,jianpin TEXT,kaomoji TEXT,sort_order INTEGER);INSERT INTO kaomoji VALUES('meiguo','mg','(•̀ᴗ•́)و',10),('jinggao','jg','(ﾟДﾟ≡ﾟдﾟ)!?',20);CREATE TABLE kaomoji_catalog(kaomoji TEXT PRIMARY KEY,keywords TEXT);INSERT INTO kaomoji_catalog VALUES('(•̀ᴗ•́)و','mei guo'),('(ﾟДﾟ≡ﾟдﾟ)!?','jing gao 警告');";

const BOTH_EXPRESSIVE: MixedExpressiveOptions = MixedExpressiveOptions {
    emoji_candidates: true,
    kaomoji_candidates: true,
    symbol_candidates: false,
};

fn expressive_fixture() -> Fixture {
    let fixture = fixture_with(EXPRESSIVE_MAIN_FIXTURE);
    Connection::open(fixture.paths.resource(assets::OTHER_DICTIONARY))
        .and_then(|db| db.execute_batch(EXPRESSIVE_OTHERS_FIXTURE))
        .expect("others fixture");
    fixture
}

fn open_expressive(
    fixture: &Fixture,
    english: EnglishInputOptions,
    expressive: MixedExpressiveOptions,
) -> NineKeySession {
    let mut session = open(&fixture.paths, true, english);
    session.set_mixed_expressive(expressive);
    session
}

fn sources(session: &NineKeySession) -> Vec<CandidateSource> {
    session.snapshot().candidate_sources
}

fn has_expressive_rows(session: &NineKeySession) -> bool {
    sources(session)
        .iter()
        .any(|source| matches!(source, CandidateSource::Emoji | CandidateSource::Kaomoji))
}

#[test]
fn digits_put_emoji_and_kaomoji_after_the_words_they_depict() {
    let fixture = expressive_fixture();
    let mut session = open_expressive(&fixture, EnglishInputOptions::default(), BOTH_EXPRESSIVE);

    // #5667：美国 后面紧跟 🇺🇸。🇺🇲 只是编码以 meiguo 开头，画的不是 美国，与接不上任何词的颜文字一起排在末尾（#5907）；mei'guo 和 mei'huo 两种读法都查到 🇺🇸，只出现一次。
    type_digits(&mut session, "634486");
    let view = session.snapshot();
    let listed = words(&session);
    assert_eq!(listed[..2], ["美国", "🇺🇸"]);
    assert_eq!(view.candidate_sources[1], CandidateSource::Emoji);
    assert_eq!(listed[listed.len() - 2..], ["🇺🇲", "(•̀ᴗ•́)و"]);
    assert_eq!(
        view.candidate_sources[listed.len() - 1],
        CandidateSource::Kaomoji
    );
    assert_eq!(listed.iter().filter(|word| *word == "🇺🇸").count(), 1);
    assert!(view.candidate_answers_key[1]);
    assert_eq!(view.candidates[1].pinyin, "634486");
    session.command(Command::Cancel);

    // #5667 的截图：警告 ⚠️，颜文字的关键词也有 警告，接在 emoji 后面；emoji 里的「警告」与拼音候选重复，不再出现。
    type_digits(&mut session, "5464426");
    assert_eq!(words(&session)[..3], ["警告", "⚠️", "(ﾟДﾟ≡ﾟдﾟ)!?"]);
    assert_eq!(
        words(&session)
            .iter()
            .filter(|word| *word == "警告")
            .count(),
        1
    );
    session.command(Command::Cancel);

    // #5667 的截图：54 是 里 李 鸡 🐔 几。🐔 的编码就是 ji，在 ji 开头的两百多行里按目录顺序靠后，靠编码完全相同的行先取才取得到。
    type_digits(&mut session, "54");
    assert_eq!(words(&session)[..4], ["里", "李", "鸡", "🐔"]);
    session.command(Command::Cancel);

    // 只开 emoji：颜文字不出现。
    let mut emoji_only = open_expressive(
        &fixture,
        EnglishInputOptions::default(),
        MixedExpressiveOptions {
            emoji_candidates: true,
            kaomoji_candidates: false,
            symbol_candidates: false,
        },
    );
    type_digits(&mut emoji_only, "634486");
    assert_eq!(words(&emoji_only)[..2], ["美国", "🇺🇸"]);
    assert_eq!(words(&emoji_only).last().map(String::as_str), Some("🇺🇲"));
    assert!(!sources(&emoji_only).contains(&CandidateSource::Kaomoji));
}

#[test]
fn expressive_rows_follow_a_leading_english_word() {
    let fixture = expressive_fixture();
    Connection::open(fixture.paths.dictionary(assets::ENGLISH_DICTIONARY))
        .unwrap()
        .execute(
            "INSERT INTO english_words(word, display, weight) VALUES ('mei', 'Mei', 5000000)",
            [],
        )
        .unwrap();
    let mut session = open_expressive(&fixture, mixed(), BOTH_EXPRESSIVE);
    // 九宫格的英文首行常见到能坐优先位置时（`english::takes_priority_slot`）占首选之后的位置；关键词里有这个英文词的 emoji 接在它后面，接不上的排在末尾。
    type_digits(&mut session, "634");
    let listed = words(&session);
    assert_eq!(listed[..3], ["美", "Mei", "🌸"]);
    assert_eq!(listed[listed.len() - 3..], ["🇺🇲", "🇺🇸", "(•̀ᴗ•́)و"]);
}

#[test]
fn both_switches_off_leave_the_list_unchanged() {
    let fixture = expressive_fixture();
    for digits in ["634486", "5464426", "94264", "63", "6"] {
        let mut off = open_expressive(&fixture, mixed(), MixedExpressiveOptions::default());
        let mut on = open_expressive(&fixture, mixed(), BOTH_EXPRESSIVE);
        type_digits(&mut off, digits);
        type_digits(&mut on, digits);
        assert!(!has_expressive_rows(&off), "{digits}");
        // 开关打开时去掉混入的行，剩下的与关闭时逐项相同：混排只插行，不动别的候选。
        let mut without_expressive = on.snapshot().candidates;
        without_expressive.retain(|item| {
            !matches!(
                item.source,
                CandidateSource::Emoji | CandidateSource::Kaomoji
            )
        });
        assert_eq!(without_expressive, off.snapshot().candidates, "{digits}");
    }
}

#[test]
fn expressive_rows_need_two_digits_and_pinyin() {
    let fixture = expressive_fixture();
    let mut session = open_expressive(&fixture, EnglishInputOptions::default(), BOTH_EXPRESSIVE);
    // 一个数字的读法 m 已经是 meiguo 的前缀，但与 26 键一样不足两个时不匹配。
    type_digits(&mut session, "6");
    assert!(!has_expressive_rows(&session));
    type_digits(&mut session, "3");
    assert!(words(&session).contains(&"🇺🇸".to_owned()));
    session.command(Command::Cancel);

    // 九键纯英文模式只拼英文词。
    session.set_english_only(true);
    type_digits(&mut session, "634486");
    assert!(!has_expressive_rows(&session));
    session.set_english_only(false);
    session.command(Command::Cancel);

    // 单字、笔画筛选针对的是汉字。
    type_digits(&mut session, "634486");
    assert!(session.set_filter(true, "").handled);
    assert!(!has_expressive_rows(&session));
    session.command(Command::Cancel);

    // 会话不允许全拼时九宫格只拼英文。
    let mut english_grid = NineKeySession::new(
        &fixture.paths,
        false,
        FrequencyAdjustmentOptions::default(),
        FuzzyPinyinOptions::default(),
        mixed(),
        false,
        false,
    );
    english_grid.set_mixed_expressive(BOTH_EXPRESSIVE);
    type_digits(&mut english_grid, "634486");
    assert!(!has_expressive_rows(&english_grid));
}

#[test]
fn expressive_rows_follow_chosen_syllables_and_splits() {
    let fixture = expressive_fixture();
    let mut session = open_expressive(&fixture, EnglishInputOptions::default(), BOTH_EXPRESSIVE);

    // 在拼音选择条上选定 nei：只剩 nei 开头的读法，🇺🇸 只对应 mei'guo，不再出现。
    type_digits(&mut session, "634486");
    let nei = spelling_index(&session, "nei");
    assert!(session.choose_spelling(nei).handled);
    assert!(!words(&session).contains(&"🇺🇸".to_owned()));
    session.command(Command::Cancel);
    type_digits(&mut session, "634486");
    let mei = spelling_index(&session, "mei");
    assert!(session.choose_spelling(mei).handled);
    assert!(words(&session).contains(&"🇺🇸".to_owned()));
    session.command(Command::Cancel);

    // 94264 可以是 xiang，🍌（xiangjiao）出现。
    type_digits(&mut session, "94264");
    assert!(words(&session).contains(&"🍌".to_owned()));
    session.command(Command::Cancel);
    // 先选定 xian 再打 4：字母同样是 xiang，但 xian 之后的 gjiao 切不成音节，🍌 不出现。
    type_digits(&mut session, "9426");
    let xian = spelling_index(&session, "xian");
    assert!(session.choose_spelling(xian).handled);
    type_digits(&mut session, "4");
    assert!(!words(&session).contains(&"🍌".to_owned()));
    session.command(Command::Cancel);
    // 用「分词」键在 xian 后面切开也一样。
    type_keys(&mut session, "9426'4");
    assert!(!words(&session).contains(&"🍌".to_owned()));
}

#[test]
fn choosing_an_expressive_row_commits_it_and_ends_the_composition() {
    let fixture = expressive_fixture();
    let mut session = open_expressive(&fixture, EnglishInputOptions::default(), BOTH_EXPRESSIVE);
    type_digits(&mut session, "634486");
    let chosen = session.select(index_of(&session, "🇺🇸"));
    assert_eq!(chosen.commit.as_deref(), Some("🇺🇸"));
    assert_eq!(chosen.diagnostic, None);
    assert!(!session.active());
    // 不是词库行：不能置顶、删除或固定位置，也不会被学成拼音词。
    type_digits(&mut session, "634486");
    let index = index_of(&session, "🇺🇸");
    assert!(!session.pin(index).handled);
    assert!(!session.remove(index).handled);
    assert!(!session.set_position(index, 2).handled);
    assert_eq!(
        sources(&session)
            .iter()
            .zip(words(&session))
            .filter(|(_, word)| word == "🇺🇸")
            .map(|(source, _)| *source)
            .collect::<Vec<_>>(),
        [CandidateSource::Emoji]
    );
}

#[test]
fn expressive_readings_are_capped_and_led_by_the_candidates() {
    let fixture = expressive_fixture();
    let mut session = open_expressive(&fixture, EnglishInputOptions::default(), BOTH_EXPRESSIVE);
    type_digits(&mut session, "94264");
    let table = spelling_table();
    let mut every: Vec<String> = table
        .paths("94264")
        .into_iter()
        .map(|path| path.concat())
        .collect();
    every.sort();
    every.dedup();
    assert!(every.len() > EXPRESSIVE_READING_LIMIT, "{every:?}");

    let readings: Vec<String> = session
        .expressive_readings(&table.paths("94264"), &[], &session.candidates)
        .into_iter()
        .map(|(reading, _)| reading)
        .collect();
    assert_eq!(readings.len(), EXPRESSIVE_READING_LIMIT);
    // 排在最前的拼音候选 香（xiang）支持的读法查在最前。
    assert_eq!(session.candidates[0].word, "香");
    assert_eq!(readings[0], "xiang");
    // 只拼了开头一个音节的路径不算读法。
    assert!(readings.iter().all(|reading| reading.len() == 5));
}

#[test]
fn shuangpin_readings_do_not_allocate_an_intermediate_boundary_table() {
    let fixture = fixture_with(SHUANGPIN_FIXTURE);
    let mut session = shuangpin_session(&fixture.paths, NineKeyShuangpinKind::Migala3);
    session.digits = "6447".into();
    let alternatives = crate::nine_key::decoding::spelling_table(session.grid).paths("6447");
    let candidates = session.candidates.clone();
    let boundaries = [2, 4];
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.expressive_readings(&alternatives, &boundaries, &candidates)
    });
    assert!(
        allocations <= 100,
        "shuangpin readings allocated an intermediate boundary table: {allocations}"
    );
}

#[test]
fn shuangpin_readings_materialize_boundaries_only_for_retained_readings() {
    let fixture = fixture_with(SHUANGPIN_FIXTURE);
    let mut session = shuangpin_session(&fixture.paths, NineKeyShuangpinKind::Migala3);
    session.digits = "94264".into();
    let alternatives = crate::nine_key::decoding::spelling_table(session.grid).paths("94264");
    let candidates = session.candidates.clone();
    let boundaries = [2, 4];
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.expressive_readings(&alternatives, &boundaries, &candidates)
    });
    assert!(
        allocations <= 100,
        "discarded shuangpin readings still materialized boundaries: {allocations}"
    );
}

#[test]
fn ordinary_nine_key_readings_borrow_shared_boundaries() {
    let fixture = expressive_fixture();
    let mut session = open_expressive(&fixture, EnglishInputOptions::default(), BOTH_EXPRESSIVE);
    session.digits = "634486".into();
    let alternatives = spelling_table().paths("634486");
    let candidates = session.candidates.clone();
    let boundaries = [3, 6];
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.expressive_readings(&alternatives, &boundaries, &candidates)
    });
    assert!(
        allocations <= 84,
        "ordinary readings copied shared boundaries: {allocations}"
    );
}

#[test]
fn expressive_readings_do_not_allocate_a_separate_locked_prefix() {
    let fixture = expressive_fixture();
    let mut session = open_expressive(&fixture, EnglishInputOptions::default(), BOTH_EXPRESSIVE);
    type_digits(&mut session, "634486");
    assert!(
        session
            .choose_spelling(spelling_index(&session, "mei"))
            .handled
    );
    let alternatives = crate::nine_key::decoding::spelling_table(session.grid).paths("486");
    let candidates = session.candidates.clone();
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.expressive_readings(&alternatives, &[], &candidates)
    });
    assert!(
        allocations <= 15,
        "locked expressive readings allocated {allocations} buffers"
    );
}

// ---- 打拼音出符号 ----

/// 正负（zheng'fu）排在 政府 后面；派（pai）是单音节名称，前面另有三个 pai 的字。
const SYMBOL_MAIN_FIXTURE: &str = "CREATE TABLE tbl_1_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_z VALUES('zheng','z','正',300),('zheng','z','政',200);CREATE TABLE tbl_1_f(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_f VALUES('fu','f','负',300),('fu','f','府',200);CREATE TABLE tbl_2_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_z VALUES('zheng''fu','zf','政府',1000),('zheng''fu','zf','正负',500);CREATE TABLE tbl_1_p(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_p VALUES('pai','p','派',900),('pai','p','排',800),('pai','p','牌',700),('pai','p','拍',600);";

const SYMBOLS_ONLY: MixedExpressiveOptions = MixedExpressiveOptions {
    emoji_candidates: false,
    kaomoji_candidates: false,
    symbol_candidates: true,
};

fn has_symbol_row(session: &NineKeySession, symbol: &str) -> bool {
    sources(session)
        .iter()
        .zip(words(session))
        .any(|(source, word)| *source == CandidateSource::Emoji && word == symbol)
}

#[test]
fn digits_spelling_a_whole_symbol_name_add_its_symbol_after_the_name() {
    let fixture = fixture_with(SYMBOL_MAIN_FIXTURE);
    let mut session = open_expressive(&fixture, EnglishInputOptions::default(), SYMBOLS_ONLY);
    // 9436438 读作 zhengfu：± 紧跟在 正负 后面，不占首位。
    type_digits(&mut session, "9436438");
    let listed = words(&session);
    assert_eq!(listed[..3], ["政府", "正负", "±"]);
    assert_eq!(sources(&session)[2], CandidateSource::Emoji);
    assert_eq!(session.snapshot().candidates[2].pinyin, "9436438");
    session.command(Command::Cancel);

    // 没打完整的名称不出。
    type_digits(&mut session, "943643");
    assert!(!has_symbol_row(&session, "±"));
    session.command(Command::Cancel);

    // 单音节名称最早排第 4 位（下标 3）。
    type_digits(&mut session, "724");
    let listed = words(&session);
    assert_eq!(listed[0], "派");
    assert_eq!(listed[3], "π");
    session.command(Command::Cancel);

    // 单字筛选时不出。
    type_digits(&mut session, "9436438");
    assert!(session.set_filter(true, "").handled);
    assert!(!has_symbol_row(&session, "±"));
    session.command(Command::Cancel);

    // 开关关着时不出，其余候选逐项相同。
    let mut off = open_expressive(
        &fixture,
        EnglishInputOptions::default(),
        MixedExpressiveOptions::default(),
    );
    let mut on = open_expressive(&fixture, EnglishInputOptions::default(), SYMBOLS_ONLY);
    type_digits(&mut off, "9436438");
    type_digits(&mut on, "9436438");
    assert!(!has_symbol_row(&off, "±"));
    let mut without_symbols = on.snapshot().candidates;
    without_symbols.retain(|item| item.source != CandidateSource::Emoji);
    assert_eq!(without_symbols, off.snapshot().candidates);
}

#[test]
fn choosing_a_symbol_row_commits_it_and_eats_every_digit() {
    let fixture = fixture_with(SYMBOL_MAIN_FIXTURE);
    let mut session = open_expressive(&fixture, EnglishInputOptions::default(), SYMBOLS_ONLY);
    type_digits(&mut session, "9436438");
    let chosen = session.select(index_of(&session, "±"));
    assert_eq!(chosen.commit.as_deref(), Some("±"));
    assert!(!session.active());
    // 不能置顶、删除或固定位置。
    type_digits(&mut session, "9436438");
    let index = index_of(&session, "±");
    assert!(!session.pin(index).handled);
    assert!(!session.remove(index).handled);
    assert!(!session.set_position(index, 2).handled);
}

/// 名称词被固定到后面的位置时，接在它后面的符号不能顶到首位。
#[test]
fn a_symbol_row_never_leads_after_its_name_is_fixed_further_down() {
    let fixture = fixture_with("CREATE TABLE tbl_1_d(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_d VALUES('da','d','大',300);CREATE TABLE tbl_1_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_y VALUES('yu','y','于',300);CREATE TABLE tbl_2_d(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_d VALUES('da''yu','dy','大于',900);");
    let mut session = open_expressive(&fixture, EnglishInputOptions::default(), SYMBOLS_ONLY);
    type_digits(&mut session, "3298");
    assert_eq!(words(&session)[..3], ["大于", ">", "＞"]);
    assert!(session.set_position(0, 3).handled);
    // 名称词留在固定的第 3 位。
    let listed = words(&session);
    assert_ne!(sources(&session)[0], CandidateSource::Emoji, "{listed:?}");
    assert_eq!(listed[2], "大于", "{listed:?}");
    assert!(listed.contains(&">".to_owned()) && listed.contains(&"＞".to_owned()));
}

#[test]
fn symbols_only_does_not_allocate_an_unused_other_dictionary_path() {
    let fixture = fixture_with(SYMBOL_MAIN_FIXTURE);
    let mut session = open_expressive(&fixture, EnglishInputOptions::default(), SYMBOLS_ONLY);
    session.digits = "9436438".into();
    let alternatives = spelling_table().paths("9436438");
    assert!(!session
        .expressive_readings(&alternatives, &[], &[])
        .is_empty());
    let candidates = session.candidates.clone();
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.expressive_candidates(&alternatives, &candidates)
    });
    assert!(
        allocations <= 1150,
        "symbols-only expressive path allocated an unused resource path: {allocations}"
    );
}

fn frozen_splits_into_syllables_at(key: &str, boundaries: &[usize]) -> bool {
    let mut start = 0;
    for &end in boundaries.iter().chain(std::iter::once(&key.len())) {
        let Some(piece) = key.get(start..end) else {
            return false;
        };
        if !piece.is_empty()
            && crate::pinyin::segment::cut_one_piece_min_segments(piece, true).is_empty()
        {
            return false;
        }
        start = end;
    }
    true
}

#[test]
fn expressive_boundary_check_matches_owned_cuts() {
    let mut inputs = vec![
        String::new(),
        "nihao".into(),
        "meiguo".into(),
        "xiangjiao".into(),
        "xi'an".into(),
        "ni''hao".into(),
        "'ni".into(),
        "ni'".into(),
        "你好".into(),
        "ni好".into(),
        "NIHAO".into(),
        "gamma".into(),
        "ni".repeat(32),
        "ni".repeat(33),
        "ni".repeat(33) + "h",
    ];
    for syllable in intact_pinyin_list() {
        for suffix in ["", "ni", "h", "'an", "好", "sahng", "zhonguo"] {
            inputs.push(format!("{syllable}{suffix}"));
        }
    }
    for key in inputs {
        let mut boundaries = vec![
            vec![],
            vec![0],
            vec![key.len()],
            vec![0, key.len()],
            vec![key.len(), key.len()],
            vec![key.len() + 1],
            vec![usize::MAX],
            vec![key.len(), 0],
        ];
        boundaries.extend((0..=key.len()).map(|at| vec![at, at]));
        for boundaries in boundaries {
            assert_eq!(
                splits_into_syllables_at(&key, &boundaries),
                frozen_splits_into_syllables_at(&key, &boundaries),
                "编码 {key:?}，边界 {boundaries:?}"
            );
        }
    }
}

#[test]
fn expressive_boundary_check_does_not_materialize_syllables() {
    use crate::ime::personal_rerank::allocations::count;
    assert!(splits_into_syllables_at("nihao", &[]));
    for (key, boundaries, expected_allocations) in [
        ("nihao".to_owned(), vec![], 0),
        ("meiguo".to_owned(), vec![3], 0),
        ("xiangjiao".to_owned(), vec![2, 5], 0),
        ("ni".repeat(32), vec![], 0),
        ("ni".repeat(33), vec![], 1),
    ] {
        let (expected, old) = count(|| frozen_splits_into_syllables_at(&key, &boundaries));
        let (actual, new) = count(|| splits_into_syllables_at(&key, &boundaries));
        assert!(expected);
        assert_eq!(actual, expected);
        eprintln!("表情边界：{} 字节 {boundaries:?}，{old} → {new}", key.len());
        assert_eq!(new, expected_allocations, "只应保留超长片段的 DP 表分配");
        assert!(new < old);
    }
}

#[test]
fn expressive_symbol_query_preserves_rows_without_cut_results() {
    use crate::ime::personal_rerank::allocations::count;
    let readings = vec!["zhengfu".to_owned()];
    let boundaries = [5];
    let current = |key: &str| splits_into_syllables_at(key, &boundaries);
    let frozen = |key: &str| frozen_splits_into_syllables_at(key, &boundaries);
    assert!(!query_symbol_readings(&readings, &current).is_empty());
    let (expected, old) = count(|| query_symbol_readings(&readings, &frozen));
    let (actual, new) = count(|| query_symbol_readings(&readings, &current));
    assert_eq!(actual, expected);
    eprintln!("符号查询：{old} → {new}");
    assert!(new < old, "符号查询仍然物化了边界切分结果");
}

#[test]
fn expressive_keys_must_split_at_the_fixed_boundaries() {
    assert!(splits_into_syllables_at("xiangjiao", &[]));
    assert!(splits_into_syllables_at("meiguo", &[3]));
    assert!(splits_into_syllables_at("meiguo", &[6]));
    assert!(splits_into_syllables_at("meiguobentuwaixiaodaoyu", &[3, 6]));
    // 编码不记音节边界，xi'ang'jiao 也是一种切法。
    assert!(splits_into_syllables_at("xiangjiao", &[2]));
    assert!(!splits_into_syllables_at("xiangjiao", &[4]));
    assert!(!splits_into_syllables_at("meiguo", &[2]));
    assert!(!splits_into_syllables_at("laugh", &[2]));
    assert!(!splits_into_syllables_at("mei", &[4]));
    assert!(letters_start_with("mei'guo", "meig"));
    assert!(!letters_start_with("mei", "meig"));
}

/// #6654：出货词库上打 `74`，左列最前面除了首选候选的读音，就是正好两键拼完的 pi、qi、ri、si，pian 这些要补键的排在它们后面。没有 `MSIME_EVAL_RESOURCES` 时跳过。
#[test]
fn real_dictionary_lists_exact_syllables_before_completions() {
    let Some(resources) = std::env::var_os("MSIME_EVAL_RESOURCES") else {
        eprintln!("skipped: MSIME_EVAL_RESOURCES is not set to a resource directory");
        return;
    };
    let user = tempfile::tempdir().expect("user directory");
    let resources = PathBuf::from(resources);
    let paths = RuntimePaths {
        resources: resources.clone(),
        user_data: user.path().to_path_buf(),
        cache: user.path().to_path_buf(),
        dictionaries: resources,
    };
    let mut session = open(&paths, false, mixed());
    type_digits(&mut session, "74");
    let spellings = session.snapshot().nine_key_spellings;
    let preferred = &spellings[0];
    let exact: Vec<&str> = spellings[1..]
        .iter()
        .map(String::as_str)
        .filter(|spelling| spelling != preferred)
        .take_while(|spelling| encode(spelling) == "74")
        .collect();
    let mut expected: Vec<&str> = ["pi", "qi", "ri", "si"]
        .into_iter()
        .filter(|spelling| spelling != preferred)
        .collect();
    let mut sorted = exact.clone();
    sorted.sort_unstable();
    expected.sort_unstable();
    assert_eq!(sorted, expected, "{spellings:?}");
}
