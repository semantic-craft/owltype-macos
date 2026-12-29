use super::*;

/// 不打切分、首页里有拼满的多音节词时，补全按权重的 `COMPLETION_WEIGHT_RATIO` 分之一与完整读法比；拼不出多音节词时照旧按原权重比，锁定的音节不算。
#[test]
fn without_a_split_a_completion_is_discounted_beside_a_spelled_phrase() {
    let fixture = fixture_with(COMPLETION_FIXTURE);
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());

    type_digits(&mut session, "3");
    assert_eq!(words(&session)[..2], ["的", "额"]);
    session.command(Command::Cancel);

    // 2443：挨个 拼满 ai'ge；吃饭 要把 f 补成 fan，权重只比 挨个 高一点，排在后面但仍在首页。
    const { assert!(1500 < 1000 * COMPLETION_WEIGHT_RATIO) };
    type_digits(&mut session, "2443");
    let shown = words(&session);
    assert_eq!(shown[0], "挨个");
    assert!(
        shown
            .iter()
            .take(DEFAULT_FIRST_PAGE_ROWS)
            .any(|word| word == "吃饭"),
        "{shown:?}"
    );
    assert_eq!(session.snapshot().nine_key_reading, "ai'ge");
    session.command(Command::Cancel);

    // 锁定 chi 之后剩下的数字只拼得出一个音节，与单独打 `3` 一样不折算，吃饭 凭权重排第一。
    type_digits(&mut session, "2443");
    let chi = session
        .snapshot()
        .nine_key_spellings
        .iter()
        .position(|spelling| spelling == "chi")
        .expect("chi offered");
    session.choose_spelling(chi);
    assert_eq!(words(&session)[0], "吃饭");
    session.command(Command::Cancel);

    // 963：我饿 拼满 wo'e，没锁定时 我的 按折算排在后面；锁定 wo 之后同上，我的 凭权重领先。
    const { assert!(150 < 100 * COMPLETION_WEIGHT_RATIO) };
    type_digits(&mut session, "963");
    assert_eq!(words(&session)[..2], ["我饿", "我的"]);
    let wo = session
        .snapshot()
        .nine_key_spellings
        .iter()
        .position(|spelling| spelling == "wo")
        .expect("wo offered");
    session.choose_spelling(wo);
    assert_eq!(words(&session)[..2], ["我的", "我饿"]);
}

/// 置顶一个被折算的补全：调频写进去的权重越不过折算，固定到第 1 位，下次打同样的数字它在首位。补全原本最重（调频不改权重）和原本较轻两种都要成立。
#[test]
fn pinning_a_discounted_completion_puts_it_first() {
    for chifan in [1500, 500] {
        let fixture =
            fixture_with(&COMPLETION_FIXTURE.replace("'吃饭',1500", &format!("'吃饭',{chifan}")));
        let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
        type_digits(&mut session, "2443");
        assert_eq!(words(&session)[0], "挨个");
        let pinned = session.pin(index_of(&session, "吃饭"));
        assert!(pinned.handled);
        assert_eq!(pinned.diagnostic, None);
        assert_eq!(words(&session)[0], "吃饭", "weight {chifan}");
        session.command(Command::Cancel);
        let mut fresh = open(&fixture.paths, false, EnglishInputOptions::default());
        type_digits(&mut fresh, "2443");
        assert_eq!(words(&fresh)[0], "吃饭", "weight {chifan}");
    }
}

/// 常见的英文坐第二位，折算只在它周围的拼音行之间调序：被折算的补全仍在首页，首页里的行与不折算时相同。权重取自 dict-v2.0.41。
#[test]
fn a_mixed_english_row_does_not_push_a_discounted_completion_off_the_first_page() {
    let fixture = fixture_with("CREATE TABLE tbl_2_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_c VALUES('chi''fan','cf','吃饭',1100);INSERT INTO tbl_2_c VALUES('ci''ge','cg','次格',700);CREATE TABLE tbl_2_a(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_a VALUES('ai''ge','ag','挨个',1000);INSERT INTO tbl_2_a VALUES('ai''he','ah','爱河',900);CREATE TABLE tbl_2_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_b VALUES('bi''he','bh','碧荷',800);INSERT INTO tbl_2_b VALUES('bi''ge','bg','笔格',600);");
    Connection::open(fixture.directory.path().join(assets::ENGLISH_DICTIONARY))
        .and_then(|db| {
            db.execute_batch("INSERT INTO english_words VALUES('chief','chief',45699591);")
        })
        .expect("english row");
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "2443");
    let shown = words(&session);
    assert_eq!(
        shown[..DEFAULT_FIRST_PAGE_ROWS],
        ["挨个", "chief", "爱河", "碧荷", "次格", "吃饭"],
        "{shown:?}"
    );
}

/// #5640：每个数字当一个音节的首字母也能出词，词库里的词和用户自己存的词都算。
#[test]
fn digits_spell_words_by_their_initials() {
    let fixture = fixture_with(INITIALS_FIXTURE);
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());

    // 不打切分时 68 也可能是一个音节（mu、ou），音节行在前，简拼行按权重跟在后面。
    type_digits(&mut session, "68");
    assert_eq!(words(&session), ["木", "欧", "每天", "明天", "那天"]);
    assert_eq!(session.snapshot().nine_key_reading, "mu");
    session.command(Command::Cancel);

    // 每个数字之间都打了切分，说的就是简拼：简拼行排到前面，读音行显示首字母。
    type_keys(&mut session, "6'8");
    assert_eq!(words(&session)[..3], ["每天", "明天", "那天"]);
    assert_eq!(session.snapshot().nine_key_reading, "m't");
    let chosen = session.select(index_of(&session, "明天"));
    assert_eq!(chosen.commit.as_deref(), Some("明天"));
    assert!(!session.active(), "an initials row consumes every digit");

    // 没有哪条音节切分能拼满 2356，简拼的 吃饭了没 直接排第一。
    type_digits(&mut session, "2356");
    assert_eq!(words(&session)[0], "吃饭了没");
    assert_eq!(session.snapshot().nine_key_reading, "c'f'l'm");
    session.command(Command::Cancel);
    type_digits(&mut session, "4455");
    assert_eq!(words(&session)[0], "关关雎鸠");
    session.command(Command::Cancel);

    // 末尾的切分说 68 是一个音节，不是两个首字母。
    type_keys(&mut session, "68'");
    assert!(!words(&session).iter().any(|word| word == "每天"));
    session.command(Command::Cancel);
    // 6'84：84 是一个音节，也不按简拼查。
    type_keys(&mut session, "6'84");
    assert!(!words(&session).iter().any(|word| word.chars().count() == 3));
    session.command(Command::Cancel);

    // 选过拼音之后不查简拼：锁定的音节已经说明了怎么切。
    type_digits(&mut session, "68");
    let mu = session
        .snapshot()
        .nine_key_spellings
        .iter()
        .position(|spelling| spelling == "mu")
        .expect("mu offered");
    session.choose_spelling(mu);
    assert!(!words(&session).iter().any(|word| word == "每天"));
}

/// 选中过的单字也应在相同九键输入的下一次候选刷新中直接位于首位，而不依赖个人上下文模型。
#[test]
fn recently_selected_candidate_leads_the_same_nine_key_context() {
    let fixture = fixture_with(
            "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('neng','n','能',1),('neng','n','恁',100),('neng','n','嫩',90),('neng','n','嗯',80),('neng','n','𠮾',70),('neng','n','莻',60);",
        );
    let mut first = open(&fixture.paths, true, EnglishInputOptions::default());
    type_digits(&mut first, "6364");
    let selected = index_of(&first, "能");
    assert!(selected > 0, "fixture must require a non-first selection");
    assert_eq!(first.select(selected).commit.as_deref(), Some("能"));

    let mut repeated = open(&fixture.paths, true, EnglishInputOptions::default());
    type_digits(&mut repeated, "6364");
    assert_eq!(words(&repeated)[0], "能");
    assert_eq!(repeated.snapshot().candidates[0].fixed_position, 1);
}

/// 置顶的最近选择和没有它时会领先的词典行被标成一次裁决，交给 runtime 的键盘模型；没有置顶时不标。
#[test]
fn a_recent_pin_and_the_dictionary_leader_are_marked_as_a_contest() {
    let fixture = fixture_with(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('neng','n','能',1),('neng','n','恁',100),('neng','n','嫩',90);",
    );
    let mut first = open(&fixture.paths, true, EnglishInputOptions::default());
    type_digits(&mut first, "6364");
    assert_eq!(words(&first)[0], "恁");
    assert!(contest_seats(&first, crate::ordering::CONTEST_RECENCY).is_empty());
    let selected = index_of(&first, "能");
    assert_eq!(first.select(selected).commit.as_deref(), Some("能"));

    let mut repeated = open(&fixture.paths, true, EnglishInputOptions::default());
    type_digits(&mut repeated, "6364");
    let snapshot = repeated.snapshot();
    assert_eq!(words(&repeated)[..2], ["能", "恁"]);
    assert_eq!(
        contest_seats(&repeated, crate::ordering::CONTEST_RECENCY),
        [0, 1]
    );
    assert_eq!(snapshot.candidate_contest.len(), snapshot.candidates.len());
}

/// 没有置顶时会领先的那一行是补全（让 对 然后）或字数不同（让 对 萨米）时不标：逐字平均分不能在这两种行之间比。
#[test]
fn a_recent_pin_is_not_contested_by_a_completion_or_a_longer_word() {
    for rival in [
        "CREATE TABLE tbl_2_r(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_r VALUES('ran''hou','rh','然后',1000);",
        "CREATE TABLE tbl_2_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_s VALUES('sa''mi','sm','萨米',1000);",
    ] {
        let fixture = fixture_with(&format!(
            "CREATE TABLE tbl_1_r(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_r VALUES('rang','r','让',1);{rival}"
        ));
        let mut first = open(&fixture.paths, true, EnglishInputOptions::default());
        type_digits(&mut first, "7264");
        let leader = words(&first)[0].clone();
        assert_ne!(leader, "让", "{rival}");
        let selected = index_of(&first, "让");
        assert_eq!(first.select(selected).commit.as_deref(), Some("让"));

        let mut repeated = open(&fixture.paths, true, EnglishInputOptions::default());
        type_digits(&mut repeated, "7264");
        assert_eq!(words(&repeated)[..2], ["让", leader.as_str()]);
        assert!(
            contest_seats(&repeated, crate::ordering::CONTEST_RECENCY).is_empty(),
            "{leader}"
        );
    }
}

fn contest_seats(session: &NineKeySession, kind: u8) -> Vec<usize> {
    session
        .snapshot()
        .candidate_contest
        .iter()
        .enumerate()
        .filter(|(_, marked)| **marked == kind)
        .map(|(seat, _)| seat)
        .collect()
}

/// 拼满读法、字数相同的前两名词典行，权重相近时标成一次裁决：读音不同（监狱/教育）和同音（他/她）都算；第二名差得太远时不标。
#[test]
fn close_spelled_runners_up_are_marked_as_a_contest() {
    let runner_up = crate::ordering::CONTEST_RUNNER_UP;
    for (weight, marked) in [(500, vec![0, 1]), (50, vec![])] {
        let fixture = fixture_with(&format!(
            "CREATE TABLE tbl_2_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_j VALUES('jiao''yu','jy','教育',1000),('jian''yu','jy','监狱',{weight});"
        ));
        let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
        type_digits(&mut session, "542698");
        assert_eq!(words(&session)[..2], ["教育", "监狱"]);
        assert_eq!(
            contest_seats(&session, runner_up),
            marked,
            "weight {weight}"
        );
    }
    let fixture = fixture_with(
        "CREATE TABLE tbl_1_t(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_t VALUES('ta','t','他',1000),('ta','t','她',600);",
    );
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    type_digits(&mut session, "82");
    assert_eq!(words(&session)[..2], ["他", "她"]);
    assert_eq!(contest_seats(&session, runner_up), [0, 1]);
}

/// 用户手动置顶的首行不标任何裁决：置顶靠调频领先（没有最近选择时）、置顶接管自动记下的第 1 槽、固定到第 1 位、置顶已经坐在第 1 槽的最近选择，四种都算。自动记下的最近选择照旧标，见 `a_recent_pin_and_the_dictionary_leader_are_marked_as_a_contest`。三种置顶都把权重抬到最高：之后选了别的词、它被挤下第 1 槽时排在第 2；固定到第 1 位不改权重，挤下去后回到词典原位。
#[test]
fn a_manual_pin_is_never_marked_as_a_contest() {
    const FIXTURE: &str = "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('neng','n','能',1),('neng','n','恁',100),('neng','n','嫩',90);";
    let marked = |session: &NineKeySession| -> Vec<usize> {
        [
            crate::ordering::CONTEST_RECENCY,
            crate::ordering::CONTEST_RUNNER_UP,
        ]
        .into_iter()
        .flat_map(|kind| contest_seats(session, kind))
        .collect()
    };
    type Manage = fn(&mut NineKeySession) -> KeyResult;
    let cases: [(&str, Manage, usize); 4] = [
        (
            "pin by weight",
            |session| session.pin(index_of(session, "能")),
            1,
        ),
        (
            "pin over a recent pick",
            |session| {
                assert!(session.select(index_of(session, "嫩")).commit.is_some());
                type_digits(session, "6364");
                assert_eq!(words(session)[0], "嫩");
                session.pin(index_of(session, "能"))
            },
            1,
        ),
        (
            "fix at 1",
            |session| session.set_position(index_of(session, "能"), 1),
            2,
        ),
        (
            "pin the recent pick",
            |session| {
                assert!(session.select(index_of(session, "能")).commit.is_some());
                type_digits(session, "6364");
                assert_eq!(words(session)[0], "能");
                assert_eq!(
                    contest_seats(session, crate::ordering::CONTEST_RECENCY),
                    [0, 1]
                );
                session.pin(0)
            },
            1,
        ),
    ];
    for (case, manage, after_another_pick) in cases {
        let fixture = fixture_with(FIXTURE);
        let mut session = open(&fixture.paths, true, EnglishInputOptions::default());
        type_digits(&mut session, "6364");
        assert_eq!(words(&session)[..2], ["恁", "嫩"], "{case}");
        assert_eq!(marked(&session), [0, 1], "{case}: runner-up before");
        assert_eq!(manage(&mut session), KeyResult::handled(), "{case}");
        assert_eq!(words(&session)[0], "能", "{case}");
        assert!(marked(&session).is_empty(), "{case}");

        let mut repeated = open(&fixture.paths, true, EnglishInputOptions::default());
        type_digits(&mut repeated, "6364");
        assert_eq!(words(&repeated)[0], "能", "{case}");
        assert!(marked(&repeated).is_empty(), "{case}: after reopening");

        assert!(repeated.select(index_of(&repeated, "嫩")).commit.is_some());
        type_digits(&mut repeated, "6364");
        assert_eq!(words(&repeated)[0], "嫩", "{case}");
        assert_eq!(index_of(&repeated, "能"), after_another_pick, "{case}");
    }
}

/// 取消固定或者把手动固定在第 1 位的词挪到别的槽位，就解除了它的手动置顶：以后它再被自动记成最近选择时，照旧交给模型裁决。固定在别的槽位的词选了也不会记成最近选择，所以挪到第 2 位之后先让别的词占掉第 2 位、再取消那个词的固定，它才重新是普通的行。
#[test]
fn unfixing_a_manual_pin_lets_its_recent_pick_be_contested() {
    for position in [0, 2] {
        let fixture = fixture_with(
            "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('neng','n','能',1),('neng','n','恁',100),('neng','n','嫩',90);",
        );
        let mut session = open(&fixture.paths, true, EnglishInputOptions::default());
        type_digits(&mut session, "6364");
        assert_eq!(
            session.set_position(index_of(&session, "能"), 1),
            KeyResult::handled()
        );
        assert_eq!(
            session.set_position(index_of(&session, "能"), position),
            KeyResult::handled(),
            "{position}"
        );
        if position == 2 {
            for slot in [2, 0] {
                assert_eq!(
                    session.set_position(index_of(&session, "嫩"), slot),
                    KeyResult::handled()
                );
            }
            assert_eq!(
                session.snapshot().candidates[index_of(&session, "能")].fixed_position,
                0
            );
        }
        assert!(session.select(index_of(&session, "能")).commit.is_some());

        let mut repeated = open(&fixture.paths, true, EnglishInputOptions::default());
        type_digits(&mut repeated, "6364");
        assert_eq!(words(&repeated)[0], "能", "{position}");
        assert_eq!(repeated.snapshot().candidates[0].fixed_position, 1);
        assert_eq!(
            contest_seats(&repeated, crate::ordering::CONTEST_RECENCY),
            [0, 1],
            "{position}"
        );
    }
}

/// 靠调频坐上首位的置顶不分锁定读法：不锁定时置顶、锁定读法后再看，或者锁定读法时置顶、不锁定再看，首行都不交给「前两名」裁决。
#[test]
fn a_weight_pin_stays_uncontested_under_another_lock() {
    for pin_locked in [false, true] {
        let fixture = fixture_with(
            "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('neng','n','能',1),('neng','n','恁',100),('neng','n','嫩',90);",
        );
        let type_neng = |session: &mut NineKeySession, locked: bool| {
            type_digits(session, "6364");
            if locked {
                assert!(
                    session
                        .choose_spelling(spelling_index(session, "neng"))
                        .handled
                );
                assert_eq!(session.snapshot().preedit, "neng");
            }
        };
        let runner_up = crate::ordering::CONTEST_RUNNER_UP;
        for locked in [false, true] {
            let mut fresh = open(&fixture.paths, true, EnglishInputOptions::default());
            type_neng(&mut fresh, locked);
            assert_eq!(words(&fresh)[..2], ["恁", "嫩"], "{locked}");
            assert_eq!(contest_seats(&fresh, runner_up), [0, 1], "{locked}");
        }
        let mut session = open(&fixture.paths, true, EnglishInputOptions::default());
        type_neng(&mut session, pin_locked);
        assert_eq!(session.pin(index_of(&session, "能")), KeyResult::handled());

        let mut repeated = open(&fixture.paths, true, EnglishInputOptions::default());
        type_neng(&mut repeated, !pin_locked);
        assert_eq!(words(&repeated)[0], "能", "pinned locked: {pin_locked}");
        assert_eq!(repeated.snapshot().candidates[0].fixed_position, 0);
        assert!(
            contest_seats(&repeated, runner_up).is_empty(),
            "pinned locked: {pin_locked}"
        );
    }
}

/// 手动置顶记的是那一个词：之后选了别的词，自动记下的最近选择接管第 1 槽，它照旧交给模型裁决。
#[test]
fn a_recent_pick_after_a_manual_pin_is_still_contested() {
    let fixture = fixture_with(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('neng','n','能',1),('neng','n','恁',100),('neng','n','嫩',90);",
    );
    let mut session = open(&fixture.paths, true, EnglishInputOptions::default());
    type_digits(&mut session, "6364");
    assert_eq!(
        session.set_position(index_of(&session, "能"), 1),
        KeyResult::handled()
    );
    assert!(session.select(index_of(&session, "嫩")).commit.is_some());

    let mut repeated = open(&fixture.paths, true, EnglishInputOptions::default());
    type_digits(&mut repeated, "6364");
    assert_eq!(words(&repeated)[0], "嫩");
    assert_eq!(repeated.snapshot().candidates[0].fixed_position, 1);
    assert_eq!(
        contest_seats(&repeated, crate::ordering::CONTEST_RECENCY),
        [0, 1]
    );
}

const SPELLING_RECENT_FIXTURE: &str =
    "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',1000);\
CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_m VALUES('mi','m','米',100),('mi','m','谜',10),('mo','m','墨',100);\
CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_h VALUES('hao','h','好',100);";

fn lock_spelling(session: &mut NineKeySession, spelling: &str) {
    let index = session
        .snapshot()
        .nine_key_spellings
        .iter()
        .position(|choice| choice == spelling)
        .expect("synthetic spelling offered");
    assert!(session.choose_spelling(index).handled);
}

/// 显式选读法再确认候选，也要让下一次未锁定的数字输入记住这次选择。
#[test]
fn spelling_selection_remembers_first_and_later_candidates_without_a_lock() {
    for (word, selected_index) in [("米", 0), ("谜", 1)] {
        let fixture = fixture_with(SPELLING_RECENT_FIXTURE);
        let mut session =
            open_with_frequency(&fixture.paths, FrequencyAdjustmentMode::Disabled, 1, 1);
        type_digits(&mut session, "64");
        assert_eq!(words(&session)[0], "你");
        lock_spelling(&mut session, "mi");
        assert_eq!(index_of(&session, word), selected_index);
        let selected = session.select(selected_index);
        assert_eq!(selected.commit.as_deref(), Some(word));
        assert_eq!(selected.diagnostic, None);
        drop(session);

        let mut repeated = open(&fixture.paths, false, EnglishInputOptions::default());
        type_digits(&mut repeated, "64");
        assert_eq!(words(&repeated)[0], word);
        assert_eq!(repeated.snapshot().candidates[0].fixed_position, 1);
        lock_spelling(&mut repeated, "ni");
        assert_eq!(words(&repeated)[0], "你");
    }
}

/// 未显式完成整串选择时，不把读法筛选本身当作最近选词。
#[test]
fn spelling_recent_requires_learning_and_an_explicit_whole_selection() {
    for case in ["learning_off", "finish", "partial", "unlocked_first"] {
        let fixture = fixture_with(SPELLING_RECENT_FIXTURE);
        let mut session =
            open_with_frequency(&fixture.paths, FrequencyAdjustmentMode::Disabled, 1, 1);
        session.learning = case != "learning_off";
        let digits = if case == "partial" { "64426" } else { "64" };
        type_digits(&mut session, digits);
        if case != "unlocked_first" {
            lock_spelling(&mut session, "mi");
        }
        let word = if case == "unlocked_first" {
            "你"
        } else {
            "米"
        };
        let index = index_of(&session, word);
        let result = if case == "finish" {
            session.finish(index)
        } else {
            session.select(index)
        };
        assert_eq!(result.commit.as_deref(), Some(word), "{case}");
        assert_eq!(result.diagnostic, None, "{case}");
        if case == "partial" {
            assert!(session.active());
        }
        let journal = fixture.paths.user(assets::USER_JOURNAL);
        for (key, spelling, value) in [("64", "mi", "米"), (digits, "mi", "米"), ("64", "ni", "你")]
        {
            assert!(
                !positions::is_fixed(&journal, &format!("nine-key:{key}:"), spelling, value),
                "{case}"
            );
            assert!(
                !positions::is_fixed(
                    &journal,
                    &format!("nine-key:{key}:{spelling}"),
                    spelling,
                    value
                ),
                "{case}"
            );
        }
    }
}

/// 未锁定的最近候选变化后，再选已有锁定首位也能更新；不同数字与读法仍隔离。
#[test]
fn spelling_recent_replaces_the_previous_unlocked_pick() {
    let fixture = fixture_with(SPELLING_RECENT_FIXTURE);
    let journal = fixture.paths.user(assets::USER_JOURNAL);
    positions::set_fixed_position(&journal, "nine-key:64:mi", "mi", "米", 1).unwrap();
    for word in ["米", "你", "米"] {
        let mut session =
            open_with_frequency(&fixture.paths, FrequencyAdjustmentMode::Disabled, 1, 1);
        type_digits(&mut session, "64");
        if word == "米" {
            lock_spelling(&mut session, "mi");
            assert_eq!(session.snapshot().candidates[0].fixed_position, 1);
        }
        let index = index_of(&session, word);
        assert_eq!(session.select(index).commit.as_deref(), Some(word));
        let mut repeated = open(&fixture.paths, false, EnglishInputOptions::default());
        type_digits(&mut repeated, "64");
        assert_eq!(words(&repeated)[0], word);
        lock_spelling(&mut repeated, "ni");
        assert_eq!(words(&repeated), ["你"]);
        repeated.command(Command::Cancel);
        type_digits(&mut repeated, "66");
        assert_eq!(words(&repeated)[0], "墨");
        assert_eq!(repeated.snapshot().candidates[0].fixed_position, 0);
    }
}

/// 读法内的位置不能覆盖未锁定上下文里同一词或其它词的手动槽位。
#[test]
fn spelling_recent_preserves_unlocked_manual_slots() {
    for selected_is_fixed in [false, true] {
        let fixture = fixture_with(SPELLING_RECENT_FIXTURE);
        let journal = fixture.paths.user(assets::USER_JOURNAL);
        positions::set_fixed_position(&journal, "nine-key:64:", "mi", "谜", 2).unwrap();
        if selected_is_fixed {
            positions::set_fixed_position(&journal, "nine-key:64:", "mi", "米", 3).unwrap();
        }
        let mut session =
            open_with_frequency(&fixture.paths, FrequencyAdjustmentMode::Disabled, 1, 1);
        type_digits(&mut session, "64");
        lock_spelling(&mut session, "mi");
        assert_eq!(session.select(0).commit.as_deref(), Some("米"));
        let mut repeated = open(&fixture.paths, false, EnglishInputOptions::default());
        type_digits(&mut repeated, "64");
        let snapshot = repeated.snapshot();
        let target = &snapshot.candidates[index_of(&repeated, "米")];
        assert_eq!(target.fixed_position, if selected_is_fixed { 3 } else { 1 });
        assert_eq!(snapshot.candidates[1].word, "谜");
        assert_eq!(snapshot.candidates[1].fixed_position, 2);
    }
}

/// #5640：两位数字的音节行比候选上限还多时（出货词库里 `68` 有两百多个单字），不打切分的简拼行也不能被截掉：前三个音节行之后，其余音节行和简拼行按权重归并。
#[test]
fn initials_rows_survive_more_syllable_rows_than_the_limit() {
    let mut main = INITIALS_FIXTURE.to_owned();
    for index in 0..CANDIDATE_LIMIT + 72 {
        let weight = 2000 - 10 * index as i64;
        main.push_str(&format!(
            "INSERT INTO tbl_1_m VALUES('mu','m','木{index}',{weight});"
        ));
    }
    let fixture = fixture_with(&main);
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    type_digits(&mut session, "68");
    let listed = words(&session);
    assert_eq!(listed.len(), CANDIDATE_LIMIT);
    // 权重最高的三个单字留在最前；木3 的权重 1970 比每天高，仍在每天前面。
    assert_eq!(listed[..5], ["木0", "木1", "木2", "木3", "木4"]);
    let position = |word: &str| {
        listed
            .iter()
            .position(|candidate| candidate == word)
            .unwrap_or_else(|| panic!("{word} was cut from {listed:?}"))
    };
    // 每天 900、明天 800 排在权重比它们低的单字之前；权重相同时音节行在前。
    assert_eq!(position("每天"), position("木110") + 1);
    assert_eq!(position("明天"), position("木120") + 1);
    assert_eq!(session.snapshot().nine_key_reading, "mu");
    session.command(Command::Cancel);

    // 打了切分时简拼行照旧排第一。
    type_keys(&mut session, "6'8");
    assert_eq!(words(&session)[..3], ["每天", "明天", "那天"]);
}

/// #5640：九宫格里分段选出来的词和选中的整句会存成用户词，下次打简拼就能出来。
#[test]
fn learned_phrases_come_back_by_their_initials() {
    let fixture = fixture_with(INITIALS_FIXTURE);
    let mut session = open(&fixture.paths, true, EnglishInputOptions::default());
    // wo'di'ge'tian'na 分两段选：我滴 + 个天呐。
    type_digits(&mut session, "963443842662");
    let first = session.select(index_of(&session, "我滴"));
    assert_eq!(first.commit.as_deref(), Some("我滴"));
    assert_eq!(first.diagnostic, None);
    assert!(session.active());
    let rest = session.select(index_of(&session, "个天呐"));
    assert_eq!(rest.commit.as_deref(), Some("个天呐"));
    assert_eq!(rest.diagnostic, None);
    assert!(!session.active());

    let mut later = open(&fixture.paths, false, EnglishInputOptions::default());
    type_keys(&mut later, "9'3'4'8'6");
    assert_eq!(words(&later)[0], "我滴个天呐");
    assert_eq!(later.snapshot().nine_key_reading, "w'd'g't'n");
    later.command(Command::Cancel);
    // 不打切分也找得到。
    type_digits(&mut later, "93486");
    assert!(words(&later).iter().any(|word| word == "我滴个天呐"));
}

/// 简拼 9'7（y's）下有两百行比 隐私 重的词，按权重只取前 `INITIALS_ROW_LIMIT` 行时 隐私 被截掉（#6185 的出货词库里它排第 285 行）。
fn crowded_initials_fixture() -> Fixture {
    let mut main = String::from(
            "CREATE TABLE tbl_1_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_y VALUES('yin','y','因',100);\
CREATE TABLE tbl_1_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_s VALUES('si','s','四',100);\
CREATE TABLE tbl_2_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_y VALUES('yin''si','ys','隐私',10);",
        );
    for index in 0..200 {
        main.push_str(&format!(
            "INSERT INTO tbl_2_y VALUES('ya''qi','yq','压{index}',{});",
            100_000 - index
        ));
    }
    fixture_with(&main)
}

fn open_with_frequency(
    paths: &RuntimePaths,
    mode: FrequencyAdjustmentMode,
    trigger_count: i32,
    linear_step: i32,
) -> NineKeySession {
    NineKeySession::new(
        paths,
        true,
        FrequencyAdjustmentOptions {
            mode,
            trigger_count,
            linear_step,
        },
        FuzzyPinyinOptions::default(),
        EnglishInputOptions::default(),
        true,
        false,
    )
}

/// 别处（26 键）提交过 `word` 一次：显式选词在个人上下文模型里记 `PERSONAL_PICK_TIMES` 次。
fn record_use(paths: &RuntimePaths, word: &str) {
    crate::user_dictionary::ngram_store::PersonalNgramStore::for_journal(
        &paths.user(assets::USER_JOURNAL),
    )
    .record(&[PersonalTransition {
        earlier: String::new(),
        previous: String::new(),
        word: word.into(),
        times: PERSONAL_PICK_TIMES,
    }])
    .expect("record a use");
}

fn personal_count(paths: &RuntimePaths, word: &str) -> u32 {
    crate::user_dictionary::ngram_store::PersonalNgramStore::for_journal(
        &paths.user(assets::USER_JOURNAL),
    )
    .model()
    .word_count(word)
}

/// #6185：用过的简拼词不会被按权重的截断截掉，并按调频模式往前挪；默认的「提到前五」一次就进第五位，再用一次进第四位。
#[test]
fn used_initials_words_survive_the_row_limit_and_move_up() {
    let fixture = crowded_initials_fixture();
    let mut session = open_with_frequency(&fixture.paths, FrequencyAdjustmentMode::Promote, 1, 1);
    type_keys(&mut session, "9'7");
    assert!(!words(&session).iter().any(|word| word == "隐私"));
    session.command(Command::Cancel);

    // 用全拼读音的数字选一次（它在 94674 下排第一，不触发词频调整），简拼列表照样认它。
    type_digits(&mut session, "94674");
    assert_eq!(index_of(&session, "隐私"), 0);
    let chosen = session.select(0);
    assert_eq!(chosen.commit.as_deref(), Some("隐私"));
    assert_eq!(chosen.diagnostic, None);
    assert_eq!(personal_count(&fixture.paths, "隐私"), PERSONAL_PICK_TIMES);
    type_keys(&mut session, "9'7");
    assert_eq!(index_of(&session, "隐私"), 4);
    assert_eq!(words(&session)[..4], ["压0", "压1", "压2", "压3"]);
    session.command(Command::Cancel);

    record_use(&fixture.paths, "隐私");
    type_keys(&mut session, "9'7");
    assert_eq!(index_of(&session, "隐私"), 3);
    session.command(Command::Cancel);
    // 不打切分时 97 拼不成任何音节，同样是简拼行领头，挪法相同。
    type_digits(&mut session, "97");
    assert_eq!(index_of(&session, "隐私"), 3);
}

/// 在简拼列表里选中挪上来的用过的词：只记进个人上下文模型，不再另调全局词频，否则一次选词挪两次（还会连带改掉 26 键里它的位置）。提到前五、触发一次：26 键用过一次在第五位，九键再选一次进第四位，和 26 键用两次的位置相同。
#[test]
fn picking_a_used_initials_word_moves_it_once() {
    let fixture = crowded_initials_fixture();
    record_use(&fixture.paths, "隐私");
    let mut session = open_with_frequency(&fixture.paths, FrequencyAdjustmentMode::Promote, 1, 1);
    type_keys(&mut session, "9'7");
    assert_eq!(index_of(&session, "隐私"), 4);
    let chosen = session.select(4);
    assert_eq!(chosen.commit.as_deref(), Some("隐私"));
    assert_eq!(chosen.diagnostic, None);
    assert_eq!(
        personal_count(&fixture.paths, "隐私"),
        2 * PERSONAL_PICK_TIMES
    );
    type_keys(&mut session, "9'7");
    assert_eq!(index_of(&session, "隐私"), 3);
    assert_eq!(words(&session)[..3], ["压0", "压1", "压2"]);
}

/// 出货词库里大量词的权重同是 100：用过的词和前一张首字母表里的几百个同权重的词并列时，也不会因为合起来截断而丢掉（9'9'2'9 的 仔细查找）。
#[test]
fn a_used_word_tied_with_a_crowded_table_is_kept() {
    let mut main = String::from(
            "CREATE TABLE tbl_2_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
CREATE TABLE tbl_2_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_y VALUES('yin''si','ys','隐私',100);",
        );
    for index in 0..INITIALS_SCAN_LIMIT + 10 {
        main.push_str(&format!(
            "INSERT INTO tbl_2_w VALUES('wa''pi','wp','瓦{index}',100);"
        ));
    }
    let fixture = fixture_with(&main);
    record_use(&fixture.paths, "隐私");
    // 调频关着也查得到；同权重的行里，先留下来的用过的词排在最前。
    let mut session = open_with_frequency(&fixture.paths, FrequencyAdjustmentMode::Disabled, 1, 1);
    type_keys(&mut session, "9'7");
    assert_eq!(index_of(&session, "隐私"), 0);
    assert_eq!(words(&session).len(), INITIALS_ROW_LIMIT);
}

/// 置顶、减半、按步长三种模式和触发次数都照调频设置算。
#[test]
fn used_initials_words_follow_the_frequency_mode_and_trigger_count() {
    let position = |mode, trigger_count, linear_step, uses| {
        let fixture = crowded_initials_fixture();
        for _ in 0..uses {
            record_use(&fixture.paths, "隐私");
        }
        let mut session = open_with_frequency(&fixture.paths, mode, trigger_count, linear_step);
        type_keys(&mut session, "9'7");
        index_of(&session, "隐私")
    };
    // 截剩的 64 行里 隐私 原本在最后（第 64 位，下标 63）。
    assert_eq!(position(FrequencyAdjustmentMode::Pin, 1, 1, 1), 0);
    assert_eq!(position(FrequencyAdjustmentMode::Halve, 1, 1, 1), 31);
    assert_eq!(position(FrequencyAdjustmentMode::Halve, 1, 1, 2), 15);
    assert_eq!(position(FrequencyAdjustmentMode::Linear, 1, 3, 2), 57);
    // 触发次数 2：用一次还不挪，用两次才算一次触发。
    assert_eq!(position(FrequencyAdjustmentMode::Promote, 2, 1, 1), 63);
    assert_eq!(position(FrequencyAdjustmentMode::Promote, 2, 1, 2), 4);
}

/// 关掉调频时用过的词只保证查得到，排在它按权重该在的位置；关掉学习时不读个人数据，列表与没用过时相同。
#[test]
fn used_initials_words_only_move_with_frequency_adjustment() {
    let fixture = crowded_initials_fixture();
    record_use(&fixture.paths, "隐私");
    let mut unadjusted =
        open_with_frequency(&fixture.paths, FrequencyAdjustmentMode::Disabled, 1, 1);
    type_keys(&mut unadjusted, "9'7");
    assert_eq!(index_of(&unadjusted, "隐私"), INITIALS_ROW_LIMIT - 1);

    let mut quiet = open(&fixture.paths, false, EnglishInputOptions::default());
    type_keys(&mut quiet, "9'7");
    assert!(!words(&quiet).iter().any(|word| word == "隐私"));
}

/// 关掉个人上下文时，模型里早先记下的使用也不再读，与 26 键的 `personal_context_applies` 一样：用过的词不再多扫出来，也不挪。
#[test]
fn earlier_uses_are_ignored_with_personal_context_off() {
    let fixture = crowded_initials_fixture();
    record_use(&fixture.paths, "隐私");
    let mut session = open_with_frequency(&fixture.paths, FrequencyAdjustmentMode::Pin, 1, 1);
    type_keys(&mut session, "9'7");
    assert_eq!(index_of(&session, "隐私"), 0);
    session.command(Command::Cancel);

    session.set_personal_context_enabled(false);
    type_keys(&mut session, "9'7");
    assert!(!words(&session).iter().any(|word| word == "隐私"));
}

/// 没打切分时数字也可能是音节：用过的简拼词挪不过前面留给最常用单字的位置；打了切分才挪到最前。
#[test]
fn used_initials_words_stay_behind_the_leading_syllable_rows() {
    let fixture = fixture_with(INITIALS_FIXTURE);
    record_use(&fixture.paths, "那天");
    let mut session = open_with_frequency(&fixture.paths, FrequencyAdjustmentMode::Pin, 1, 1);
    type_digits(&mut session, "68");
    assert_eq!(words(&session), ["木", "欧", "那天", "每天", "明天"]);
    session.command(Command::Cancel);
    type_keys(&mut session, "6'8");
    assert_eq!(words(&session)[..3], ["那天", "每天", "明天"]);
    session.command(Command::Cancel);

    // 几个用过的词抢同一个位置时，原来靠前（权重高）的先占。
    record_use(&fixture.paths, "明天");
    type_keys(&mut session, "6'8");
    assert_eq!(words(&session)[..3], ["明天", "那天", "每天"]);
}

/// 九键选中的多字词库词（首位也算）、分段连成的词组都记进个人上下文模型；单字不记，关掉个人上下文时不记。
#[test]
fn nine_key_picks_are_recorded_for_the_initials() {
    let fixture = fixture_with(INITIALS_FIXTURE);
    let mut session = open(&fixture.paths, true, EnglishInputOptions::default());
    type_digits(&mut session, "963443842662");
    session.select(index_of(&session, "我滴"));
    let rest = session.select(index_of(&session, "个天呐"));
    assert_eq!(rest.diagnostic, None);
    for word in ["我滴", "个天呐", "我滴个天呐"] {
        assert_eq!(
            personal_count(&fixture.paths, word),
            PERSONAL_PICK_TIMES,
            "{word}"
        );
    }
    type_digits(&mut session, "68");
    session.select(index_of(&session, "木"));
    assert_eq!(personal_count(&fixture.paths, "木"), 0);

    session.set_personal_context_enabled(false);
    type_keys(&mut session, "6'8");
    session.select(index_of(&session, "每天"));
    assert_eq!(personal_count(&fixture.paths, "每天"), 0);
}

/// 不学习或取消时不造词；选中词库里本来就有的整词也不重复写。
#[test]
fn only_chosen_pieces_become_words() {
    let fixture = fixture_with(INITIALS_FIXTURE);
    let mut quiet = open(&fixture.paths, false, EnglishInputOptions::default());
    type_digits(&mut quiet, "963443842662");
    quiet.select(index_of(&quiet, "我滴"));
    quiet.select(index_of(&quiet, "个天呐"));
    type_digits(&mut quiet, "93486");
    assert!(
        !words(&quiet).iter().any(|word| word == "我滴个天呐"),
        "learning off still stored"
    );
    quiet.command(Command::Cancel);

    let mut session = open(&fixture.paths, true, EnglishInputOptions::default());
    type_digits(&mut session, "963443842662");
    session.select(index_of(&session, "我滴"));
    session.command(Command::Cancel);
    type_digits(&mut session, "843");
    session.command(Command::Cancel);
    type_digits(&mut session, "93486");
    assert!(
        !words(&session).iter().any(|word| word == "我滴个天呐"),
        "a cancelled composition stored a phrase"
    );
}

/// 与全拼键盘的 `finish_composition` 相同：先选掉一段再打标点（`finish`），用户选的段和替他选的余下部分连成一个词存起来。
#[test]
fn finishing_stores_the_chosen_pieces_with_the_rest() {
    let fixture = fixture_with(INITIALS_FIXTURE);
    let mut session = open(&fixture.paths, true, EnglishInputOptions::default());
    type_digits(&mut session, "963443842662");
    session.select(index_of(&session, "我滴"));
    assert_eq!(words(&session)[0], "个天呐");
    let rest = session.finish(0);
    assert_eq!(rest.commit.as_deref(), Some("个天呐"));
    assert_eq!(rest.diagnostic, None);
    assert!(!session.active());
    type_keys(&mut session, "9'3'4'8'6");
    assert_eq!(words(&session)[0], "我滴个天呐");
}

/// 会话不允许全拼时九宫格只拼英文：没有音节、没有拼音行，拼音词库也不打开。
#[test]
fn without_quanpin_the_grid_spells_english_only() {
    let fixture = fixture();
    let mut session = NineKeySession::new(
        &fixture.paths,
        false,
        FrequencyAdjustmentOptions::default(),
        FuzzyPinyinOptions::default(),
        mixed(),
        false,
        false,
    );
    type_digits(&mut session, "64");
    assert!(session.snapshot().nine_key_spellings.is_empty());
    assert!(!words(&session).contains(&"你".to_owned()));
    assert!(session.dictionary.is_none());

    let mut pinyin = open(&fixture.paths, false, mixed());
    type_digits(&mut pinyin, "64");
    assert!(words(&pinyin).contains(&"你".to_owned()));
    assert!(pinyin.dictionary.is_some());
}
