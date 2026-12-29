use super::*;
use crate::types::{CandidateSource, NineKeyShuangpinKind, DEFAULT_FIRST_PAGE_ROWS};
use rusqlite::Connection;

// 九键的单测按电话键盘写，这几个函数固定取九键。
fn encode(pinyin: &str) -> String {
    KeyGrid::NineKey.encode(pinyin)
}

fn word_matches_digits(word: &str, digits: &str) -> bool {
    super::english::word_matches_digits(KeyGrid::NineKey, word, digits)
}

fn initials_codes(digits: &str, limit: usize) -> Option<Vec<String>> {
    super::candidates::initials_codes(KeyGrid::NineKey, digits, limit)
}

fn letter_prefixes(digits: &str, budget: usize) -> Vec<String> {
    super::english::letter_prefixes(KeyGrid::NineKey, digits, budget)
}

fn spelling_table() -> &'static SpellingTable {
    crate::nine_key::decoding::spelling_table(KeyGrid::NineKey)
}

#[test]
fn spelling_match_indices_reuse_storage() {
    let table = spelling_table();
    let prior = SyllablePrior::default();
    let mut destination = Vec::with_capacity(128);
    let mut matches = Vec::new();
    table.spellings_for_into("64", 0, None, &prior, &mut destination, &mut matches);
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        table.spellings_for_into("64", 0, None, &prior, &mut destination, &mut matches);
    });
    assert!(
        allocations <= destination.len() + 1,
        "拼写匹配刷新不应重新申请索引工作区：{allocations} 次分配，{} 个读音",
        destination.len()
    );
}

#[test]
fn syllable_prior_does_not_clone_static_spelling_keys() {
    let table = spelling_table();
    let weights = HashMap::new();
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        SyllablePrior::from_weights(&table.syllables, &weights)
    });
    assert!(
        allocations <= 4,
        "静态九键音节表的频度索引不应复制音节和前缀键：{allocations} 次分配"
    );
}

fn fitting_syllables(prefix: &str, digits: &str) -> (usize, usize, bool) {
    super::decoding::fitting_syllables(KeyGrid::NineKey, prefix, digits)
}

fn next_seeds(
    candidates: &[WordItem],
    digits: &str,
    previous: &mut Vec<String>,
    seeds: &mut Vec<String>,
) {
    super::decoding::next_seeds(KeyGrid::NineKey, candidates, digits, previous, seeds);
}

impl SpellingTable {
    fn new(syllables: &[&str]) -> Self {
        Self::build(KeyGrid::NineKey, syllables)
    }
}

fn item(word: &str, digits: &str, weight: i64, source: CandidateSource) -> WordItem {
    WordItem::new(digits, word, weight, source, "")
}

fn detached() -> NineKeySession {
    NineKeySession::new(
        &RuntimePaths::default(),
        false,
        FrequencyAdjustmentOptions::default(),
        FuzzyPinyinOptions::default(),
        EnglishInputOptions::default(),
        true,
        false,
    )
}

// ---- Ported from test_nine_key_session.cpp against the session itself ----

const MAIN_FIXTURE: &str = "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_n VALUES('ni','n','你',100);CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_m VALUES('mi','m','米',50);CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_h VALUES('hao','h','好',100);CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',1000);";
const ENGLISH_FIXTURE: &str = "CREATE TABLE english_words(word TEXT,display TEXT,weight INTEGER);INSERT INTO english_words VALUES('ok','ok',900);INSERT INTO english_words VALUES('old','old',1000);INSERT INTO english_words VALUES('older','older',800);INSERT INTO english_words VALUES('ogham','ogham',0);INSERT INTO english_words VALUES('qq','QQ',500);";

struct Fixture {
    directory: tempfile::TempDir,
    paths: RuntimePaths,
}

fn fixture() -> Fixture {
    fixture_with(MAIN_FIXTURE)
}

fn fixture_with(main: &str) -> Fixture {
    let directory = tempfile::tempdir().expect("temporary directory");
    let root = directory.path().to_path_buf();
    Connection::open(root.join(assets::MAIN_DICTIONARY))
        .and_then(|db| db.execute_batch(main))
        .expect("main fixture");
    Connection::open(root.join(assets::ENGLISH_DICTIONARY))
        .and_then(|db| db.execute_batch(ENGLISH_FIXTURE))
        .expect("english fixture");
    let paths = RuntimePaths {
        resources: root.clone(),
        user_data: root.clone(),
        cache: root.clone(),
        dictionaries: root,
    };
    Fixture { directory, paths }
}

fn open(paths: &RuntimePaths, learning: bool, english: EnglishInputOptions) -> NineKeySession {
    let frequency = FrequencyAdjustmentOptions {
        mode: if learning {
            FrequencyAdjustmentMode::Promote
        } else {
            FrequencyAdjustmentMode::Disabled
        },
        ..FrequencyAdjustmentOptions::default()
    };
    NineKeySession::new(
        paths,
        learning,
        frequency,
        FuzzyPinyinOptions::default(),
        english,
        true,
        false,
    )
}

fn mixed() -> EnglishInputOptions {
    EnglishInputOptions {
        mixed_candidates: true,
        ..EnglishInputOptions::default()
    }
}

fn type_digits(session: &mut NineKeySession, digits: &str) {
    for digit in digits.bytes() {
        assert!(session.character(digit).handled, "digit {digit} unhandled");
    }
}

fn index_of(session: &NineKeySession, word: &str) -> usize {
    session
        .snapshot()
        .candidates
        .iter()
        .position(|item| item.word == word)
        .unwrap_or_else(|| panic!("missing candidate {word}"))
}

fn words(session: &NineKeySession) -> Vec<String> {
    session
        .snapshot()
        .candidates
        .into_iter()
        .map(|item| item.word.into_string())
        .collect()
}

const INITIALS_FIXTURE: &str = "CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_m VALUES('mu','m','木',100);CREATE TABLE tbl_1_o(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_o VALUES('ou','o','欧',50);CREATE TABLE tbl_1_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_w VALUES('wo','w','我',100);CREATE TABLE tbl_1_d(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_d VALUES('di','d','滴',60);CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_g VALUES('ge','g','个',100);CREATE TABLE tbl_1_t(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_t VALUES('tian','t','天',100);CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_n VALUES('na','n','呐',40);CREATE TABLE tbl_2_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_m VALUES('mei''tian','mt','每天',900);INSERT INTO tbl_2_m VALUES('ming''tian','mt','明天',800);CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_n VALUES('na''tian','nt','那天',300);CREATE TABLE tbl_2_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_w VALUES('wo''di','wd','我滴',30);CREATE TABLE tbl_3_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_3_g VALUES('ge''tian''na','gtn','个天呐',20);CREATE TABLE tbl_4_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_4_c VALUES('chi''fan''le''mei','cflm','吃饭了没',100);CREATE TABLE tbl_4_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_4_g VALUES('guan''guan''ju''jiu','ggjj','关关雎鸠',1605);CREATE TABLE tbl_5_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);";

fn type_keys(session: &mut NineKeySession, keys: &str) {
    for key in keys.bytes() {
        assert!(session.character(key).handled, "key {key} unhandled");
    }
}

const COMPLETION_FIXTURE: &str = "CREATE TABLE tbl_1_d(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_d VALUES('de','d','的',1000);CREATE TABLE tbl_1_e(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_e VALUES('e','e','额',900);CREATE TABLE tbl_1_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_c VALUES('chi','c','吃',500);CREATE TABLE tbl_1_a(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_a VALUES('ai','a','爱',800);CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_g VALUES('ge','g','个',900);CREATE TABLE tbl_1_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_w VALUES('wo','w','我',700);CREATE TABLE tbl_2_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_c VALUES('chi''fan','cf','吃饭',1500);CREATE TABLE tbl_2_a(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_a VALUES('ai''ge','ag','挨个',1000);CREATE TABLE tbl_2_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_w VALUES('wo''de','wd','我的',150);INSERT INTO tbl_2_w VALUES('wo''e','we','我饿',100);";

mod editing;
mod expressive;
mod grids;
mod learning;
mod precise;
mod ranking;
mod sentences;
mod spelling;
mod storage;

fn path(syllables: &[&str]) -> Path {
    syllables
        .iter()
        .map(|syllable| (*syllable).to_owned())
        .collect()
}

fn spelling_index(session: &NineKeySession, spelling: &str) -> usize {
    session
        .snapshot()
        .nine_key_spellings
        .iter()
        .position(|s| s == spelling)
        .unwrap_or_else(|| panic!("missing spelling {spelling}"))
}

fn spelled(
    word: &str,
    digits: &str,
    canonical: &str,
    weight: i64,
    source: CandidateSource,
) -> WordItem {
    let mut row = item(word, digits, weight, source);
    row.canonical_pinyin = canonical.into();
    row
}

fn ranked(mut candidates: Vec<WordItem>, prefer_exact: bool) -> Vec<String> {
    rank_candidates(&mut candidates, prefer_exact, false, None, KeyGrid::NineKey);
    candidates
        .into_iter()
        .map(|item| item.word.into_string())
        .collect()
}

fn shuangpin_session(paths: &RuntimePaths, kind: NineKeyShuangpinKind) -> NineKeySession {
    let mut session = open(paths, false, mixed());
    let table = crate::nine_key_shuangpin::resolve(kind, None).unwrap();
    session.set_grid(KeyGrid::NineKeyShuangpin(table));
    session
}

/// 九键双拼的测试词库：米旮旯 3 下 你好 是 64 47，中国 是 81 46，安 和 班 都是 25，路 是 50（u 在 0 键），走过 的 z 在 9 键、中国 的 zh 在 8 键。
const SHUANGPIN_FIXTURE: &str = "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_n VALUES('ni','n','你',100);CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_h VALUES('hao','h','好',100);CREATE TABLE tbl_1_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_z VALUES('zhong','z','中',300);CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_g VALUES('guo','g','国',200);CREATE TABLE tbl_1_a(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_a VALUES('an','a','安',150);CREATE TABLE tbl_1_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_b VALUES('ban','b','班',120);CREATE TABLE tbl_1_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_l VALUES('lu','l','路',90);CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',1000);CREATE TABLE tbl_2_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_2_z VALUES('zhong''guo','zg','中国',900),('zou''guo','zg','走过',950);";
