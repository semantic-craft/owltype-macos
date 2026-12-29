use super::*;

#[test]
fn consuming_digits_drops_covered_locked_syllables() {
    let mut session = detached();
    session.digits = "64426".into();
    session.locked = vec!["ni".into(), "hao".into()];
    session.consume(2);
    assert_eq!(session.digits, "426");
    assert_eq!(session.locked, ["hao"]);
    // An English row's code is the word, which may run past the digits.
    session.consume(10);
    assert!(session.digits.is_empty());
    assert!(session.locked.is_empty());
}

#[test]
fn consuming_digits_reuses_split_storage() {
    let mut session = detached();
    session.digits = "64426".into();
    session.splits = vec![2, 4];
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| session.consume(2));
    assert_eq!(session.splits, [2]);
    assert_eq!(allocations, 0);
}

#[test]
fn snapshot_shows_locked_syllables_before_the_open_digits() {
    let mut session = detached();
    session.digits = "64426".into();
    assert_eq!(session.snapshot().preedit, "64426");
    session.locked = vec!["ni".into()];
    assert_eq!(session.snapshot().preedit, "ni'426");
    session.locked.push("hao".into());
    session.candidates = vec![
        item("你好", "64426", 1000, CandidateSource::Database),
        item("你", "64", 100, CandidateSource::Database),
    ];
    let view = session.snapshot();
    assert_eq!(view.preedit, "ni'hao");
    assert_eq!(view.editing_text, "64426");
    assert_eq!(view.caret_position, 5);
    assert_eq!(view.scheme, SchemeType::Quanpin);
    assert_eq!(view.candidate_answers_key, [true, false]);
    assert_eq!(view.candidate_sources, [CandidateSource::Database; 2]);
    assert_eq!(view.candidate_annotations, ["", ""]);
    assert_eq!(session.ranking_context(), "nine-key:64426:ni'hao");
}

#[test]
fn snapshot_reuses_locked_prefix_length_for_an_initial() {
    let mut session = detached();
    session.digits = "644269".into();
    session.locked = vec!["ni".into(), "hao".into()];
    session.initial = Some(Initial {
        letter: b'n',
        typed: 6,
        splits: 0,
    });
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| session.snapshot());
    assert!(
        allocations <= 2,
        "九键快照预编辑缓冲扩容产生了 {allocations} 次分配"
    );
}

/// 按切分查出的词库行的 `pinyin` 是它覆盖的那段数字；同样长度的行共用一份字符串，不各自申请。简拼行就地改写自己的缓冲区，不在此列。
#[test]
fn rows_with_the_same_covered_digits_share_one_pinyin_buffer() {
    let fixture = fixture_with(
            "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_n VALUES('ni','n','你',100);INSERT INTO tbl_1_n VALUES('ni','n','尼',90);INSERT INTO tbl_1_n VALUES('ni','n','泥',80);CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_m VALUES('mi','m','米',50);INSERT INTO tbl_1_m VALUES('mi','m','秘',40);CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_h VALUES('hao','h','好',100);CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',1000);INSERT INTO tbl_2_n VALUES('ni''hui','nh','你会',900);CREATE TABLE tbl_2_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_m VALUES('mi''hu','mh','迷糊',800);",
        );
    for digits in ["64426", "64", "644"] {
        let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
        type_digits(&mut session, digits);
        let rows: Vec<&WordItem> = session
            .candidates
            .iter()
            .filter(|item| reads_pinyin(item.source) && !is_initials_row(item))
            .collect();
        assert!(rows.len() >= 3, "{digits}: {:?}", session.candidates);
        for row in &rows {
            assert!(digits.starts_with(row.pinyin.as_str()), "{digits}: {row:?}");
        }
        let mut compared = 0;
        for (index, row) in rows.iter().enumerate() {
            for other in &rows[index + 1..] {
                if row.pinyin == other.pinyin {
                    assert!(
                        row.pinyin.shares_storage_with(&other.pinyin),
                        "{digits}: {} and {} hold separate copies of {}",
                        row.word,
                        other.word,
                        row.pinyin
                    );
                    compared += 1;
                }
            }
        }
        assert!(compared > 0, "{digits}: no two rows cover the same digits");
    }
}

#[test]
fn digits_offer_readings_and_ranked_english() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    assert!(!session.character(b'0').handled && !session.character(b'1').handled);
    // old is more frequent, but 65 spells ok exactly.
    type_digits(&mut session, "65");
    assert_eq!(words(&session), ["ok", "old", "older"]);
    assert_eq!(
        session.snapshot().nine_key_spellings,
        ["o", "M", "N", "O", "6"]
    );
    session.command(Command::Cancel);

    // 64426 is ni'hao and also the only code for ogham; spelling it exactly does not earn a zero-weight word the second slot. The two-syllable lattice adds a Generated 米好 that covers every digit, so it ranks above the two-digit dictionary rows (tests-inventory.md §2.4).
    type_digits(&mut session, "64426");
    let view = session.snapshot();
    assert_eq!(words(&session), ["你好", "米好", "你", "米", "ogham"]);
    assert_eq!(view.candidate_sources[1], CandidateSource::Generated);
    assert_eq!(
        view.nine_key_spellings,
        ["ni", "mi", "o", "M", "N", "O", "6"]
    );
    assert_eq!(view.candidate_answers_key[..4], [true, true, false, false]);
    // Within one coverage bucket no dictionary row follows a synthesised one.
    for pair in view.candidates.windows(2) {
        if pair[0].pinyin.len() == pair[1].pinyin.len() && pair[0].source.is_generated_or_fallback()
        {
            assert!(
                !pair[1].source.is_dictionary(),
                "{} after {}",
                pair[1].word,
                pair[0].word
            );
        }
    }
    session.command(Command::Cancel);

    type_digits(&mut session, "6");
    assert_eq!(
        words(&session),
        ["你", "米"],
        "mixed English waits for the minimum prefix"
    );
    assert_eq!(session.snapshot().candidates[0].pinyin, "6");
}

#[test]
fn unfinished_top_candidate_does_not_displace_complete_readings() {
    let fixture = fixture_with("CREATE TABLE tbl_1_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_s VALUES('shi','s','是',10000);");
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    type_digits(&mut session, "74");
    let view = session.snapshot();
    assert_eq!(
        view.candidates
            .first()
            .map(|candidate| candidate.word.as_str()),
        Some("是")
    );
    // 同样两键的音节按内嵌的音节频度表排，不看夹具词库的单字。
    assert_eq!(&view.nine_key_spellings[..4], ["qi", "si", "ri", "pi"]);
}

#[test]
fn selecting_a_nine_key_candidate_does_not_clone_unused_row_fields() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64426");
    let index = index_of(&session, "你好");

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.select(index));

    assert_eq!(result.commit.as_deref(), Some("你好"));
    assert!(
        allocations <= 1,
        "九键选择候选复制无用行字段产生了 {allocations} 次分配"
    );
}

#[test]
fn choosing_a_nine_key_letter_does_not_clone_spelling_choices() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64426");
    let index = session
        .snapshot()
        .nine_key_spellings
        .iter()
        .position(|spelling| spelling == "N")
        .unwrap();

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.choose_spelling(index));

    assert!(result.handled);
    assert!(
        allocations <= 347,
        "九键选择字母复制音节列表产生了 {allocations} 次分配"
    );
}

#[test]
fn split_refresh_reuses_normalized_boundaries() {
    let fixture = fixture();
    let mut plain = open(&fixture.paths, false, EnglishInputOptions::default());
    plain.digits = "644".into();
    plain.refresh();
    let (_, plain_allocations) =
        crate::ime::personal_rerank::allocations::count(|| plain.refresh());
    let mut split = open(&fixture.paths, false, EnglishInputOptions::default());
    split.digits = "644".into();
    split.splits = vec![2];
    split.refresh();
    let (_, split_allocations) =
        crate::ime::personal_rerank::allocations::count(|| split.refresh());

    assert!(
        split_allocations <= 151,
        "split refresh should keep normalized boundaries off the heap: {split_allocations}"
    );
    assert!(split_allocations < plain_allocations);
}

#[test]
fn refresh_reuses_candidate_pinyin_storage() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.digits = "64".into();
    session.refresh();
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| session.refresh());
    assert!(
        allocations <= 149,
        "candidate pinyin normalization allocated {allocations} buffers"
    );
}

#[test]
fn refresh_appends_key_choices_without_a_temporary_vector() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.digits = "64".into();
    session.refresh();
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| session.refresh());
    let spellings = session.snapshot().nine_key_spellings;
    assert!(spellings.ends_with(
        &["o", "M", "N", "O", "6"]
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>()
    ));
    assert!(
        allocations <= 110,
        "key choices refresh allocations: {allocations}"
    );
}

#[test]
fn refresh_reuses_reading_storage() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.digits = "64426".into();
    session.refresh();

    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| session.refresh());
    assert!(allocations < 601, "九键读音热刷新分配了 {allocations} 次");
}

#[test]
fn refresh_reuses_search_pages_and_releases_them_outside_pinyin_composition() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.digits = "64426".into();
    session.refresh();
    session.refresh();
    let pages: Vec<_> = session
        .path_scratch
        .pages
        .iter()
        .map(|page| (page.as_ptr(), page.capacity()))
        .collect();
    assert!(pages.iter().any(|(_, capacity)| *capacity != 0));
    session.refresh();
    assert_eq!(
        pages,
        session
            .path_scratch
            .pages
            .iter()
            .map(|page| (page.as_ptr(), page.capacity()))
            .collect::<Vec<_>>()
    );
    session.english_only = true;
    session.refresh();
    assert!(session.path_scratch.pages.is_empty());
    session.english_only = false;
    session.refresh();
    assert!(!session.path_scratch.pages.is_empty());
    session.digits.clear();
    session.refresh();
    assert!(session.path_scratch.pages.is_empty());
}

#[test]
fn commit_raw_releases_search_pages_before_returning() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.digits = "64426".into();
    session.refresh();
    assert!(!session.path_scratch.pages.is_empty());
    let result = session.command(Command::CommitRaw);
    assert_eq!(result.commit.as_deref(), Some("64426"));
    assert!(session.path_scratch.pages.is_empty());
}

#[test]
fn refresh_reuses_split_path_storage() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.digits = "64426".into();
    session.refresh();
    let pointer = session.path_buffer[0][0].as_ptr();
    let capacity = session.path_buffer[0][0].capacity();
    session.refresh();
    assert_eq!(session.path_buffer[0][0].as_ptr(), pointer);
    assert_eq!(session.path_buffer[0][0].capacity(), capacity);
}

#[test]
fn refresh_reuses_candidate_vector_storage() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.digits = "64".into();
    session.refresh();
    let pointer = session.candidates.as_ptr();
    let capacity = session.candidates.capacity();
    assert!(capacity > 0);
    session.refresh();
    assert_eq!(session.candidates.as_ptr(), pointer);
    assert_eq!(session.candidates.capacity(), capacity);
}

#[test]
fn refresh_reuses_spelling_vector_storage() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.digits = "64426".into();
    session.refresh();
    let pointer = session.spellings.as_ptr();
    let capacity = session.spellings.capacity();
    assert!(capacity > 0);
    session.refresh();
    assert_eq!(session.spellings.as_ptr(), pointer);
    assert_eq!(session.spellings.capacity(), capacity);
}

#[test]
fn refresh_keeps_spelling_string_buffers() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.digits = "64".into();
    session.refresh();
    let expected = session.snapshot();
    // 排名会移动行，给每个音节留下足够容量后，按指针集合检查复用。
    let syllables = session.spellings.len() - session.key_choices("64").len();
    assert!(syllables > 0);
    for value in &mut session.spellings[..syllables] {
        value.reserve(64);
    }
    let mut before: Vec<_> = session.spellings[..syllables]
        .iter()
        .map(|value| value.as_ptr())
        .collect();
    before.sort_unstable();
    session.refresh();
    assert_eq!(session.snapshot(), expected);
    let mut after: Vec<_> = session.spellings[..syllables]
        .iter()
        .map(|value| value.as_ptr())
        .collect();
    after.sort_unstable();
    assert_eq!(after, before, "刷新不应清空已有音节字符串");
    assert!(session.spellings[..syllables]
        .iter()
        .all(|value| value.capacity() >= 64));
}

#[test]
fn refresh_discards_spellings_when_there_is_no_pinyin_target() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.digits = "64".into();
    session.refresh();
    assert!(!session.spellings.is_empty());
    session.set_english_only(true);
    assert!(session.spellings.is_empty());
    session.set_english_only(false);
    assert!(!session.spellings.is_empty());
    session.pinyin = false;
    session.refresh();
    assert!(session.spellings.is_empty());
    session.pinyin = true;
    session.refresh();
    assert!(!session.spellings.is_empty());
    // 没有撤销选项的全锁定状态也不能带出上一次的读音。
    session.locked = vec!["ni".to_owned()];
    session.refresh();
    assert!(session.spellings.is_empty());
    session.locked.clear();
    session.refresh();
    assert!(!session.spellings.is_empty());
    session.command(Command::Cancel);
    assert!(session.spellings.is_empty());
}

#[test]
fn locked_refresh_reuses_the_existing_ranking_context_prefix() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    type_digits(&mut session, "64426");
    assert!(
        session
            .choose_spelling(spelling_index(&session, "ni"))
            .handled
    );
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| session.refresh());
    assert!(
        allocations <= 106,
        "locked refresh rebuilt the ranking context prefix: {allocations}"
    );
}

#[test]
fn finish_reuses_the_first_commit_buffer() {
    let fixture = fixture_with(INITIALS_FIXTURE);
    let mut session = open(&fixture.paths, true, EnglishInputOptions::default());
    type_digits(&mut session, "963443842662");
    assert!(session.select(index_of(&session, "我滴")).handled);

    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| session.finish(0));
    assert!(
        allocations <= 32,
        "九键结束组字复制了首段提交文本：{allocations} 次分配"
    );
}

#[test]
fn choosing_a_spelling_with_a_split_does_not_allocate_a_second_partition() {
    let fixture = fixture();
    let mut plain = open(&fixture.paths, false, mixed());
    type_digits(&mut plain, "64426");
    let index = plain
        .spellings
        .iter()
        .position(|spelling| spelling == "ni")
        .unwrap();
    let (_, plain_allocations) =
        crate::ime::personal_rerank::allocations::count(|| plain.choose_spelling(index));

    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64426");
    session.splits = vec![2];
    session.refresh();
    let index = session
        .spellings
        .iter()
        .position(|spelling| spelling == "ni")
        .unwrap();
    let (_, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.choose_spelling(index));

    assert!(
        allocations <= plain_allocations,
        "九键选择带切分的音节分配多于无切分路径：{allocations} > {plain_allocations}"
    );
}
