use super::*;

fn sentence_words(session: &NineKeySession) -> Vec<String> {
    session
        .snapshot()
        .candidates
        .into_iter()
        .filter(is_lattice_sentence)
        .map(|item| item.word.into_string())
        .collect()
}

/// #6059：九键遵守句子联想的词网格开关和整句备选开关，与 26 键一致。
#[test]
fn sentence_rows_follow_the_sentence_association_options() {
    let fixture = fixture_with(&format!(
        "{MAIN_FIXTURE}INSERT INTO tbl_1_h VALUES('hao','h','号',50);"
    ));
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64426");
    assert_eq!(sentence_words(&session), ["米好"]);

    session.set_sentence_options(
        SentenceAssociationOptions {
            word_lattice: false,
            ..SentenceAssociationOptions::default()
        },
        false,
    );
    assert!(sentence_words(&session).is_empty(), "{:?}", words(&session));
    assert_eq!(words(&session), ["你好", "你", "米", "ogham"]);

    // 每条切分交回全部整句读法：mi'hao 的 米号 和 ni'hao 的 你号 也出来了。
    session.set_sentence_options(SentenceAssociationOptions::default(), true);
    let sentences = sentence_words(&session);
    for sentence in ["米好", "米号", "你号"] {
        assert!(
            sentences.iter().any(|word| word == sentence),
            "{sentences:?}"
        );
    }
    session.command(Command::Cancel);

    // 打开之前就设好的会话，第一次打开词库时就带上设置。
    let mut fresh = open(&fixture.paths, false, mixed());
    fresh.set_sentence_options(
        SentenceAssociationOptions {
            word_lattice: false,
            ..SentenceAssociationOptions::default()
        },
        false,
    );
    type_digits(&mut fresh, "64426");
    assert!(sentence_words(&fresh).is_empty(), "{:?}", words(&fresh));
}

/// #10603：整句关掉时首行只覆盖前面一段（`你好` 覆盖 `64426`），读音行后面接的是没覆盖那段最可能的拼音，不是原样的数字 `926`；用户打的切分照样守住，切不成音节的尾段里切不开的键单独成段、显示这个键上的字母。
#[test]
fn uncovered_tail_reads_as_pinyin_when_sentences_are_off() {
    let fixture = fixture_with(&format!(
            "{MAIN_FIXTURE}CREATE TABLE tbl_1_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_y VALUES('yao','y','要',100);"
        ));
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.set_sentence_options(
        SentenceAssociationOptions {
            word_lattice: false,
            ..SentenceAssociationOptions::default()
        },
        false,
    );
    type_digits(&mut session, "64426926");
    assert!(sentence_words(&session).is_empty(), "{:?}", words(&session));
    assert_eq!(words(&session).first().map(String::as_str), Some("你好"));
    assert_eq!(session.snapshot().nine_key_reading, "ni'hao'yao");
    session.command(Command::Cancel);

    // 尾段里用户打的切分：`92'6` 只能是两段。
    type_keys(&mut session, "6442692'6");
    let reading = session.snapshot().nine_key_reading;
    assert!(reading.starts_with("ni'hao'"), "{reading}");
    let tail: Vec<&str> = reading["ni'hao'".len()..].split('\'').collect();
    assert_eq!(tail.len(), 2, "{reading}");
    assert!(
        tail.iter()
            .all(|syllable| syllable.bytes().all(|byte| byte.is_ascii_lowercase())),
        "{reading}"
    );
    session.command(Command::Cancel);

    // 没打完的尾段显示为音节的开头字母。
    type_digits(&mut session, "644269");
    let reading = session.snapshot().nine_key_reading;
    assert!(reading.starts_with("ni'hao'"), "{reading}");
    assert!(
        !reading.bytes().any(|byte| byte.is_ascii_digit()),
        "{reading}"
    );
    session.command(Command::Cancel);

    // 切不成音节的尾段不再显示键码：`77` 不是任何音节的开头，整串切不开，候选退到能切成完整音节的前 5 键，首行是 `你好`；两个 7 各自成段。
    type_digits(&mut session, "6442677");
    assert_eq!(session.snapshot().nine_key_reading, "ni'hao's's");
    assert_eq!(session.candidates[0].word, "你好");
    assert_eq!(session.candidates[0].pinyin, "64426");
}

/// 九键打 我们走路去（966369685878）首选曾是「我们有巨乳」：zou/you、lu/ju、qu/ru 同码，粗俗词 巨乳 靠多字词奖励被拼进整句。粗俗词不进词网格之后，整串打出来的候选里没有它；整串就是它的读音时它照样是候选。权重取自 dict-v2.0.39。
#[test]
fn sentences_are_not_assembled_from_offensive_words() {
    let fixture = fixture_with(
        "CREATE TABLE tbl_1_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_w VALUES('wo','w','我',30000000);
CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_m VALUES('men','m','们',3000000);
CREATE TABLE tbl_2_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_2_w VALUES('wo''men','wm','我们',13696325);
CREATE TABLE tbl_3_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_3_w VALUES('wo''men''you','wmy','我们有',83600);
INSERT INTO tbl_3_w VALUES('wo''men''zou','wmz','我们走',4361);
CREATE TABLE tbl_1_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_y VALUES('you','y','有',15615006);
INSERT INTO tbl_1_y VALUES('you','y','又',2794198);
CREATE TABLE tbl_1_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_z VALUES('zou','z','走',1052468);
CREATE TABLE tbl_1_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_j VALUES('ju','j','据',323831);
CREATE TABLE tbl_1_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_l VALUES('lu','l','路',476190);
CREATE TABLE tbl_1_q(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_q VALUES('qu','q','去',9884736);
CREATE TABLE tbl_1_r(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_r VALUES('ru','r','如',2514076);
INSERT INTO tbl_1_r VALUES('ru','r','乳',26706);
CREATE TABLE tbl_2_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_2_j VALUES('ju''ru','jr','巨乳',3174);
CREATE TABLE tbl_2_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_2_z VALUES('zou''lu','zl','走路',163972);
CREATE TABLE tbl_2_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_2_y VALUES('you''ju','yj','邮局',22016);",
    );
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "966369685878");
    let sentences = sentence_words(&session);
    assert!(!sentences.is_empty(), "{:?}", words(&session));
    assert!(
        words(&session).iter().all(|word| !word.contains("巨乳")),
        "{:?}",
        words(&session)
    );
    session.command(Command::Cancel);

    type_digits(&mut session, "5878");
    assert!(words(&session).contains(&"巨乳".to_owned()));
}

/// 含粗俗词的长词条也不拼进整句：九键打 我们要发展经济吧，发展 与 发现 同码（9426），词库里的 净鸡巴（jing'ji'ba，100）靠两个音节的奖励压过 经济|吧，首选曾是「我们要发现净鸡巴」。权重取自 dict-v2.0.39。
#[test]
fn sentences_are_not_assembled_from_words_containing_offensive_words() {
    let fixture = fixture_with(
        "CREATE TABLE tbl_1_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_w VALUES('wo','w','我',26297004);
CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_m VALUES('men','m','们',544382);
CREATE TABLE tbl_2_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_2_w VALUES('wo''men','wm','我们',13696325);
CREATE TABLE tbl_3_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_3_w VALUES('wo''men''yao','wmy','我们要',330188);
CREATE TABLE tbl_1_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_y VALUES('yao','y','要',7812383);
CREATE TABLE tbl_1_f(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_f VALUES('fa','f','发',666088);
CREATE TABLE tbl_1_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_z VALUES('zhan','z','展',973557);
CREATE TABLE tbl_1_x(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_x VALUES('xian','x','现',299876);
CREATE TABLE tbl_2_f(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_2_f VALUES('fa''xian','fx','发现',3492384);
INSERT INTO tbl_2_f VALUES('fa''zhan','fz','发展',2158053);
CREATE TABLE tbl_1_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_j VALUES('jing','j','经',289401);
INSERT INTO tbl_1_j VALUES('jing','j','净',14695);
INSERT INTO tbl_1_j VALUES('ji','j','济',7885);
INSERT INTO tbl_1_j VALUES('ji','j','鸡',7677);
CREATE TABLE tbl_2_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_2_j VALUES('jing''ji','jj','经济',849252);
INSERT INTO tbl_2_j VALUES('ji''ba','jb','鸡巴',2190);
CREATE TABLE tbl_3_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_3_j VALUES('jing''ji''ba','jjb','净鸡巴',100);
CREATE TABLE tbl_1_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_b VALUES('ba','b','吧',8469475);
INSERT INTO tbl_1_b VALUES('ba','b','巴',16099);",
    );
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "9663692632942654645422");
    assert!(
        !sentence_words(&session).is_empty(),
        "{:?}",
        words(&session)
    );
    assert!(
        words(&session).iter().all(|word| !word.contains("鸡巴")),
        "{:?}",
        words(&session)
    );
}

/// 键盘模型读不到时（测试目录里没有模型文件）没有模型行；词网格开关关着时，为重排解出的整句照样去掉，与 26 键里模型重排失败时一样。
#[test]
fn a_missing_keyboard_model_leaves_the_lattice_rows_to_their_switch() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    let neural = |word_lattice| SentenceAssociationOptions {
        word_lattice,
        neural_keyboard: true,
        show_next_on_duplicate: false,
        ..Default::default()
    };
    session.set_sentence_options(neural(true), false);
    type_digits(&mut session, "64426");
    assert_eq!(sentence_words(&session), ["米好"]);
    assert!(!session
        .snapshot()
        .candidates
        .iter()
        .any(|item| item.source == CandidateSource::NeuralKeyboard));
    session.set_sentence_options(neural(false), false);
    assert!(sentence_words(&session).is_empty(), "{:?}", words(&session));
}

#[test]
fn the_rescoring_context_keeps_the_characters_the_model_reads() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    let long: String = "甲乙".repeat(CONTEXT_CHARACTERS);
    session.set_rescoring_context(&long);
    assert_eq!(
        session.rescoring_context.chars().count(),
        CONTEXT_CHARACTERS
    );
    assert!(long.ends_with(&session.rescoring_context));
    session.set_rescoring_context("今天");
    assert_eq!(session.rescoring_context, "今天");
}

fn sentence(word: &str, weight: i64) -> WordItem {
    let mut item = item(word, "64426", weight, CandidateSource::Generated);
    item.sentence_association = true;
    item
}

#[test]
fn lattice_sentence_slots_filter_in_order_without_allocations() {
    let mut candidates = Vec::new();
    candidates.push(item("跳过来源", "64426", 0, CandidateSource::Database));
    candidates.push(sentence("整句 0", 0));
    candidates.push(sentence("整句 1", 0));
    let mut non_sentence = sentence("跳过标记", 0);
    non_sentence.sentence_association = false;
    candidates.push(non_sentence);
    for index in 2..14 {
        candidates.push(sentence(&format!("整句 {index}"), 0));
    }

    let ((slots, len), allocations) =
        crate::ime::personal_rerank::allocations::count(|| collect_lattice_sentences(&candidates));

    assert_eq!(len, MAX_RERANK_PATHS);
    assert_eq!(slots[0].map(|item| item.word.as_str()), Some("整句 0"));
    assert_eq!(slots[1].map(|item| item.word.as_str()), Some("整句 1"));
    assert_eq!(
        slots[MAX_RERANK_PATHS - 1].map(|item| item.word.as_str()),
        Some("整句 11")
    );
    assert_eq!(allocations, 0);
}

#[test]
fn rerank_cache_match_uses_borrowed_rows_without_allocating() {
    let rows = [sentence("整句 0", 17), sentence("整句 1", 23)];
    let scored = [Some(&rows[0]), Some(&rows[1])];
    let entry = RerankEntry {
        context: "上文".to_owned(),
        sentences: rows
            .iter()
            .map(|row| (row.word.to_string(), comparable_weight(row)))
            .collect(),
        ranked: vec!["整句 1".to_owned(), "整句 0".to_owned()],
    };
    let (matches, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        rerank_cache_matches(&entry, "上文", &scored)
    });
    assert!(matches);
    assert_eq!(allocations, 0);
    assert!(!rerank_cache_matches(&entry, "别的上下文", &scored));
}

fn row_sources(candidates: &[WordItem]) -> Vec<(&str, CandidateSource)> {
    candidates
        .iter()
        .map(|item| (item.word.as_str(), item.source))
        .collect()
}

/// 模型挑的整句改成 `NeuralKeyboard` 行，紧跟词网格最好的整句，规则同 `lattice::merge::reranked_block`。
#[test]
fn the_keyboard_pick_follows_the_best_lattice_sentence() {
    use CandidateSource::{Database, Generated, NeuralKeyboard};
    let list = || {
        vec![
            item("你好", "64426", 1000, Database),
            sentence("米好", -1000),
            sentence("你号", -2000),
            sentence("米号", -3000),
        ]
    };
    let ranked = |sentences: &[&str]| -> Vec<String> {
        sentences.iter().map(|word| (*word).to_owned()).collect()
    };

    let mut candidates = list();
    place_keyboard_pick(
        &mut candidates,
        &ranked(&["米号", "米好", "你号"]),
        false,
        true,
    );
    assert_eq!(
        row_sources(&candidates),
        [
            ("你好", Database),
            ("米好", Generated),
            ("米号", NeuralKeyboard),
            ("你号", Generated)
        ]
    );

    // 模型也最看好词网格那一句：默认不出模型行，`show_next_on_duplicate` 时接着取下一句。
    let mut candidates = list();
    place_keyboard_pick(
        &mut candidates,
        &ranked(&["米好", "你号", "米号"]),
        false,
        true,
    );
    assert_eq!(row_sources(&candidates), row_sources(&list()));
    let mut candidates = list();
    place_keyboard_pick(
        &mut candidates,
        &ranked(&["米好", "你号", "米号"]),
        true,
        true,
    );
    assert_eq!(candidates[2].word, "你号");
    assert_eq!(candidates[2].source, NeuralKeyboard);

    // 词网格开关关着：只留模型那一行；模型没有重排时一行整句也不留。
    let mut candidates = list();
    place_keyboard_pick(
        &mut candidates,
        &ranked(&["米号", "米好", "你号"]),
        false,
        false,
    );
    assert_eq!(
        row_sources(&candidates),
        [("你好", Database), ("米号", NeuralKeyboard)]
    );
    // 模型也最看好词网格那一句时照样出模型行：词网格那一行不显示，与 `reranked_block` 不带词网格最好的整句时相同。
    let mut candidates = list();
    place_keyboard_pick(
        &mut candidates,
        &ranked(&["米好", "你号", "米号"]),
        false,
        false,
    );
    assert_eq!(
        row_sources(&candidates),
        [("你好", Database), ("米好", NeuralKeyboard)]
    );
    let mut candidates = list();
    place_keyboard_pick(&mut candidates, &[], false, false);
    assert_eq!(row_sources(&candidates), [("你好", Database)]);
}

/// 77 拼不出任何音节：混输关着也给英文词，不然这串数字一行候选都没有。拼音有读法时混输开关照旧说了算。
#[test]
fn digits_without_a_reading_offer_english_even_with_mixing_off() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    type_digits(&mut session, "77");
    assert_eq!(words(&session), ["QQ"]);
    session.command(Command::Cancel);
    type_digits(&mut session, "64426");
    assert!(!words(&session).contains(&"ogham".to_owned()));
}

#[test]
fn a_missing_english_dictionary_means_no_english_rows() {
    let fixture = fixture();
    std::fs::remove_file(fixture.paths.dictionary(assets::ENGLISH_DICTIONARY))
        .expect("remove msime-english.db");
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64");
    assert_eq!(words(&session), ["你", "米", "你好"]);
    session.set_english_only(true);
    assert!(words(&session).is_empty());
}
