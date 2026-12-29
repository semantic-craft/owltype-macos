//! Session-level tests: the caret-prefix rules of upstream bc46f27, wubi mixed routing (overlays.md §3.3, no C++ oracle), the personal-learning windows through `set_clock`, and ports of the `test_input_session.cpp`, `test_temporary_input_session.cpp` and `test_runtime_isolation.cpp` cases the goldens do not pin down. Every fixture is built inline, as the reference ctests did.

#[path = "tests/schemes/bilingual_glide.rs"]
mod bilingual_glide;
#[path = "tests/schemes/bilingual_glide_quality.rs"]
mod bilingual_glide_quality;
#[path = "tests/ranking/fuzzy_heaviest.rs"]
mod fuzzy_heaviest;
#[path = "tests/composition/helpcode_demotion.rs"]
mod helpcode_demotion;
#[path = "tests/composition/invalid_pinyin.rs"]
mod invalid_pinyin;
#[path = "tests/ranking/sentence_excluded.rs"]
mod sentence_excluded;
#[path = "tests/schemes/shuangpin_mixed_initials.rs"]
mod shuangpin_mixed_initials;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rusqlite::Connection;

use super::editing::quanpin_raw_boundaries;
use super::{Clock, HelpcodeTrigger, Session, SessionOptions};
use crate::assets;
use crate::local::date_time::LocalDateTime;
use crate::paths::RuntimePaths;
use crate::types::{
    CandidateEdge, CandidateSource, Command, FrequencyAdjustmentMode, FrequencyAdjustmentOptions,
    LocalInputMode, SchemeKey, SchemeSet, SchemeType, ShuangpinProfileKind,
    DEFAULT_FIRST_PAGE_ROWS,
};
use crate::user_dictionary::ngram_store::flush_all;
use crate::KeyGrid;

/// test_input_session.cpp:390-430 (fixture M), the rows the portable-selection, caret and edge cases read.
const QUANPIN_FIXTURE: &str =
    "CREATE TABLE tbl_2_n(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', '你好', 200);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', '拟好', 100);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', '𠀀方案𠮷', 90);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', 'C语言 2', 80);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', 'GitHub', 70);\
CREATE TABLE tbl_2_b(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_2_b VALUES('bu''hao', 'bh', '不好', 200);\
INSERT INTO tbl_2_b VALUES('bu''hao', 'bh', '补好', 100);\
CREATE TABLE tbl_1_x(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_1_x VALUES('xi', 'x', '西', 100);\
CREATE TABLE tbl_2_t(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_t VALUES('te''le','tl','特乐',100);\
CREATE TABLE tbl_3_x(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
CREATE TABLE tbl_1_t(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_t VALUES('te','t','特',100);\
CREATE TABLE tbl_1_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_l VALUES('le','l','乐',100);\
CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_h VALUES('hao','h','好',100);\
CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',100);\
CREATE TABLE tbl_4_x(key TEXT,jp TEXT,value TEXT,weight INTEGER);";

/// Upstream bc46f27 `run_caret_prefix_session_tests`.
const CARET_PREFIX_FIXTURE: &str =
    "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',100);\
INSERT INTO tbl_1_n VALUES('ni','n','拟',90);\
CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',200);\
INSERT INTO tbl_2_n VALUES('ni''hao','nh','拟好',100);\
CREATE TABLE tbl_1_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_s VALUES('shi','sh','是',100);\
CREATE TABLE tbl_1_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_j VALUES('jie','j','接',100);\
CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('aaaa','工',100);\
INSERT INTO wubi86 VALUES('aaaa','或',50);";

/// A wubi code that is also two quanpin syllables, so one mixed list holds both producers: 工 from the wubi table, 哥哥 and 个 from quanpin.
const WUBI_ROUTING_FIXTURE: &str = "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('gege','工',100);\
CREATE TABLE tbl_2_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_g VALUES('ge''ge','gg','哥哥',1000);\
CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_g VALUES('ge','g','个',500);\
INSERT INTO tbl_1_g VALUES('ge','g','各',400);";

const WUBI_BIANYI_FIXTURE: &str = "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('bian','便',100);\
CREATE TABLE tbl_1_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_b VALUES('bian','b','边',500);\
CREATE TABLE tbl_2_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_b VALUES('bian''yi','by','编译',1000);";

const WUBI_XUQIU_FIXTURE: &str = "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('xuq','绞',10);\
INSERT INTO wubi86 VALUES('xuqi','纯音乐',9);\
CREATE TABLE tbl_2_x(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_x VALUES('xu''qi','xq','续期',16735);\
INSERT INTO tbl_2_x VALUES('xu''qiu','xq','需求',519652);";

const WUBI_HANGUO_FIXTURE: &str = "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('hang','虛',10);\
CREATE TABLE tbl_2_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_h VALUES('han''guo','hg','韩国',500496);";

const WUBI_EDU_FIXTURE: &str = "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('edui','膫',10);\
INSERT INTO wubi86 VALUES('eduq','须将',9);\
CREATE TABLE tbl_2_e(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_e VALUES('e''du','ed','额度',103485);";

/// test_personal_context_input_session.cpp:136-149 with test_pick_pair_input_session.cpp:73-94's shan/shui rows.
const CONTEXT_FIXTURE: &str = "CREATE TABLE tbl_1_n(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','甲',100),('ni','n','乙',90),('ni','n','丙',80);\
CREATE TABLE tbl_1_h(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_1_h VALUES('hao','h','子',100),('hao','h','丑',90),('hao','h','寅',80);\
CREATE TABLE tbl_2_n(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',1000);\
CREATE TABLE tbl_1_s(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_1_s VALUES('shan','s','闪',100),('shan','s','山',90),('shui','s','睡',100),('shui','s','水',90);\
CREATE TABLE tbl_2_s(key TEXT, jp TEXT, value TEXT, weight INTEGER);";

const ENGLISH_FIXTURE: &str = "INSERT INTO english_words VALUES('he','HE',110);\
INSERT INTO english_words VALUES('hello','Hello',100);\
INSERT INTO english_words VALUES('help','Help',90);";

/// One directory standing in for all four runtime roots, as the reference session tests used.
struct Fixture {
    directory: tempfile::TempDir,
    /// 单独放打包词库的资源根；缺省和代次目录相同，只有需要区分打包原值与学习后工作值时才设置。
    bundle: Option<PathBuf>,
}

fn prediction_fixture() -> Fixture {
    Fixture::new(
        "CREATE TABLE tbl_1_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_c VALUES('chi','c','吃',1000);
CREATE TABLE tbl_2_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_2_c VALUES('chi''fan','cf','吃饭',100);
CREATE TABLE tbl_3_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_3_c VALUES('chi''dong''xi','cdx','吃东西',80);
INSERT INTO tbl_3_c VALUES('chi''fan''cai','cfc','吃饭菜',60);
CREATE TABLE tbl_1_f(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_f VALUES('fan','f','饭',1000);
CREATE TABLE tbl_2_f(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_2_f VALUES('fan''hou','fh','饭后',50);
CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_n VALUES('ni','n','你',1000);",
    )
}

impl Fixture {
    fn new(main_sql: &str) -> Self {
        let directory = tempfile::tempdir().expect("temporary directory");
        Connection::open(directory.path().join(assets::MAIN_DICTIONARY))
            .and_then(|connection| connection.execute_batch(main_sql))
            .expect("fixture msime-pinyin.db");
        let helpcodes = directory.path().join("helpcodes");
        std::fs::create_dir_all(&helpcodes).expect("helpcode directory");
        std::fs::write(helpcodes.join("helpcode.txt"), "你=ab\n拟=cd\n好=ef\n").expect("helpcodes");
        Self {
            directory,
            bundle: None,
        }
    }

    /// 在资源根单独放一份 `msime-wubi.db`，模拟发布包里未被学习改写的打包码表。
    fn with_wubi_bundle(mut self, sql: &str) -> Self {
        let resources = self.path().join("bundle");
        std::fs::create_dir_all(&resources).expect("bundle directory");
        Connection::open(resources.join(assets::WUBI_DICTIONARY))
            .and_then(|connection| connection.execute_batch(sql))
            .expect("fixture msime-wubi.db");
        self.bundle = Some(resources);
        self
    }

    fn with_english(self, sql: &str) -> Self {
        let path = self.path().join(assets::ENGLISH_DICTIONARY);
        crate::ensure_english_schema(&path).expect("english schema");
        Connection::open(&path)
            .and_then(|connection| connection.execute_batch(sql))
            .expect("fixture msime-english.db");
        self
    }

    fn path(&self) -> &Path {
        self.directory.path()
    }

    fn paths(&self) -> RuntimePaths {
        let root = self.path().to_path_buf();
        RuntimePaths {
            resources: self.bundle.clone().unwrap_or_else(|| root.clone()),
            user_data: root.clone(),
            cache: root.clone(),
            dictionaries: root,
        }
    }

    fn options(&self) -> SessionOptions {
        let mut options = SessionOptions::new(self.paths());
        // 这些测试按参照实现的默认值写成：辅助码开、表名 `lantian`（引擎库默认关，见 `SessionOptions::new`）。
        options.helpcode = true;
        options.helpcode_schema = "lantian".to_owned();
        // Frequency learning off, as the reference session tests configured it, so only the behaviour under test moves the order.
        options.frequency = FrequencyAdjustmentOptions {
            mode: FrequencyAdjustmentMode::Disabled,
            trigger_count: 1,
            linear_step: 1,
        };
        options
    }

    fn session(&self) -> Session {
        Session::new(self.options()).expect("session")
    }

    fn session_with(&self, configure: impl FnOnce(&mut SessionOptions)) -> Session {
        let mut options = self.options();
        configure(&mut options);
        Session::new(options).expect("session")
    }

    fn main_db(&self) -> PathBuf {
        self.path().join(assets::MAIN_DICTIONARY)
    }

    fn journal(&self) -> PathBuf {
        self.path().join(assets::USER_JOURNAL)
    }
}

fn type_text(session: &mut Session, text: &str) {
    for byte in text.bytes() {
        assert!(
            session.character(byte, false).handled,
            "{:?} of {text:?} was not handled",
            byte as char
        );
    }
}

fn words(session: &Session) -> Vec<String> {
    session
        .snapshot()
        .candidates
        .into_iter()
        .map(|item| item.word.into_string())
        .collect()
}

fn index_of(session: &Session, word: &str) -> usize {
    words(session)
        .iter()
        .position(|candidate| candidate == word)
        .unwrap_or_else(|| panic!("{word} is not a candidate of {:?}", words(session)))
}

fn select_word(session: &mut Session, word: &str) -> crate::types::KeyResult {
    let index = index_of(session, word);
    session.select(index)
}

fn count(database: &Path, sql: &str) -> i64 {
    Connection::open(database)
        .and_then(|connection| connection.query_row(sql, [], |row| row.get(0)))
        .unwrap_or(0)
}

/// A steady clock tests move by hand, and a pinned wall clock.
#[derive(Clone)]
struct TestClock {
    now: Arc<Mutex<Instant>>,
}

impl TestClock {
    fn install(session: &mut Session) -> Self {
        let clock = Self {
            now: Arc::new(Mutex::new(Instant::now())),
        };
        let steady = clock.now.clone();
        session.set_clock(Clock {
            steady: Box::new(move || *steady.lock().expect("clock")),
            local: Arc::new(|| LocalDateTime {
                year: 2026,
                month: 8,
                day: 9,
                weekday: 0,
                hour: 14,
                minute: 30,
                second: 0,
            }),
        });
        clock
    }

    fn advance(&self, by: Duration) {
        *self.now.lock().expect("clock") += by;
    }
}

// ---- pure helpers ----

// ---- caret prefix (upstream bc46f27) ----

// ---- 触屏触点（#10018） ----

/// a 到 z 排成一行，键宽 10、键高 10。
fn touch_geometry() -> Arc<crate::touch::KeyGeometry> {
    let mut keys = [[0.0f32; 4]; 26];
    for (index, key) in keys.iter_mut().enumerate() {
        *key = [index as f32 * 10.0, 0.0, 10.0, 10.0];
    }
    Arc::new(crate::touch::KeyGeometry::new(3, &keys, None, &[]).unwrap())
}

/// 当前请求带着的触点。
fn request_touches(session: &Session) -> Vec<Option<crate::touch::KeyTouch>> {
    session.input.engine.request().key_touches.clone()
}

/// 合成词库：小鹤 mw gr xi 是没关系，r 按成邻键 f 就成了 gen（跟）。
const TOUCH_TYPO_FIXTURE: &str = "CREATE TABLE tbl_1_m(key TEXT, jp TEXT, value TEXT, weight INTEGER);INSERT INTO tbl_1_m VALUES('mei','m','没',1000);CREATE TABLE tbl_1_g(key TEXT, jp TEXT, value TEXT, weight INTEGER);INSERT INTO tbl_1_g VALUES('gen','g','跟',1000),('guan','g','关',500);CREATE TABLE tbl_1_x(key TEXT, jp TEXT, value TEXT, weight INTEGER);INSERT INTO tbl_1_x VALUES('xi','x','系',1000);CREATE TABLE tbl_2_g(key TEXT, jp TEXT, value TEXT, weight INTEGER);INSERT INTO tbl_2_g VALUES('guan''xi','gx','关系',100000);";

/// QWERTY 字母键，键宽 10、键高 14，每排比上一排右移半个键。
fn qwerty_geometry() -> Arc<crate::touch::KeyGeometry> {
    qwerty_geometry_moving(&[])
}

/// 同一个代次（5）的 QWERTY 字母键，`moved` 里的键挪到给定的键心。
fn qwerty_geometry_moving(moved: &[(u8, f32, f32)]) -> Arc<crate::touch::KeyGeometry> {
    let mut keys = [[0.0f32; 4]; 26];
    for (letters, left, y) in [
        ("qwertyuiop", 5.0, 7.0),
        ("asdfghjkl", 10.0, 21.0),
        ("zxcvbnm", 20.0, 35.0),
    ] {
        for (column, letter) in letters.bytes().enumerate() {
            keys[usize::from(letter - b'a')] = [left + 10.0 * column as f32, y, 10.0, 14.0];
        }
    }
    for &(key, x, y) in moved {
        keys[usize::from(key - b'a')][..2].copy_from_slice(&[x, y]);
    }
    Arc::new(crate::touch::KeyGeometry::new(5, &keys, None, &[]).unwrap())
}

// ---- 双拼触点纠错的学习（#10018） ----

/// `TOUCH_TYPO_FIXTURE` 加上整句学习要写的三字表，选中纠错整句不带诊断。
fn touch_learning_fixture() -> Fixture {
    Fixture::new(&format!(
        "{TOUCH_TYPO_FIXTURE}CREATE TABLE tbl_3_m(key TEXT, jp TEXT, value TEXT, weight INTEGER);"
    ))
}

fn touch_shuangpin(options: &mut SessionOptions) {
    options.scheme = SchemeType::Shuangpin;
    options.autocorrect_types =
        crate::types::autocorrect_type::TRANSPOSITION | crate::types::autocorrect_type::NEIGHBOR;
}

/// 带触点打小鹤 `mwgfxi`：`toward_r` 时 f 那一键落在 f 和左上方的 r 之间（落点支持改成 gr），否则每键都按在键心。
fn type_touched(session: &mut Session, toward_r: bool) {
    for (index, byte) in b"mwgfxi".iter().enumerate() {
        let (dx, dy) = if index == 3 && toward_r {
            (-5, -10)
        } else {
            (0, 0)
        };
        session.set_key_touch(Some(crate::touch::KeyTouch { dx, dy, copy: 0 }));
        session.character(*byte, false);
    }
}

fn shuangpin_typo_count(fixture: &Fixture, column: &str) -> Option<i64> {
    Connection::open(fixture.journal())
        .ok()?
        .query_row(
            &format!("SELECT {column} FROM shuangpin_typo_counts WHERE profile='xiaohe' AND typed='gf' AND intended='gr'"),
            [],
            |row| row.get(0),
        )
        .ok()
}

fn shuangpin_suppressions(fixture: &Fixture) -> i64 {
    Connection::open(fixture.journal())
        .and_then(|journal| {
            journal.query_row(
                "SELECT coalesce(sum(commits),0) FROM shuangpin_autocorrect_suppressions WHERE profile='xiaohe' AND input='mwgfxi'",
                [],
                |row| row.get(0),
            )
        })
        .unwrap_or(0)
}

/// 首选规则可用时的计价参数（其余照默认值）：分数比字面整句高就算明显更优，改动的那一键原价不超过 10。f 那一键落在 f 和 r 正中时原价是 B = 8。
fn lead_tuning() -> crate::touch::TouchTuning {
    crate::touch::TouchTuning {
        lead_margin: 0.0,
        lead_penalty: 10.0,
        ..crate::touch::TouchTuning::default()
    }
}

/// Thirty `ni` characters, more than the 24 a lone initial lists before expansion, plus the `ni'hao` rows.
fn initial_fixture() -> Fixture {
    let rows: Vec<String> = (0..30)
        .map(|i| {
            format!(
                "('ni','n','{}',{})",
                char::from_u32(0x4e00 + i).unwrap(),
                1000 - i
            )
        })
        .collect();
    Fixture::new(&format!(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES{};\
CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_h VALUES('hao','h','好',100);\
CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',5000);",
        rows.join(",")
    ))
}

/// 真实词库里 `hello` 拆不开（he'l'lo），全拼只能给出 和、何 这类前半截的字；英文库里正好有这个词。
const HELLO_FIXTURE: &str = "CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_h VALUES('he','h','和',200);\
INSERT INTO tbl_1_h VALUES('he','h','何',100);\
CREATE TABLE tbl_1_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_l VALUES('lo','l','咯',100);";

fn candidate_sources(session: &Session) -> Vec<CandidateSource> {
    session
        .snapshot()
        .candidates
        .into_iter()
        .map(|item| item.source)
        .collect()
}

// ---- 日文混输（实验选项）----

/// 日文混输的拼音词库：`kaishi` 有整段的词 开始，`ohayou`、`sugoi`、`tabemasu` 只有单字。
const JAPANESE_MIXING_FIXTURE: &str =
    "CREATE TABLE tbl_2_k(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_k VALUES('kai''shi','ks','开始',300);\
CREATE TABLE tbl_1_k(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_k VALUES('kai','k','开',100);\
CREATE TABLE tbl_1_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_s VALUES('shi','s','是',100),('su','s','苏',100);\
CREATE TABLE tbl_1_o(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_o VALUES('o','o','哦',100);\
CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_h VALUES('ha','h','哈',100);\
CREATE TABLE tbl_1_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_y VALUES('you','y','有',100),('yo','y','哟',90);\
CREATE TABLE tbl_1_t(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_t VALUES('ta','t','他',100);\
CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_m VALUES('ma','m','吗',100);";

/// 日文模型：おはよう、かいし（開始）、すごい有完整词条，食べ和ます拼出 `tabemasu`；没有にはお之类的词条，`nihao` 只能靠未知假名拼出来。かい、しょう是两拍的词条；すこし（少し）的成本超过「认得」的上限（每假名 1800）。
fn japanese_mixing_model() -> Vec<u8> {
    crate::japanese::decoder::test_model::bytes(
        &[
            ("おはよう", "おはよう", 0, 0, 500),
            ("かい", "会", 0, 0, 400),
            ("かいし", "開始", 0, 0, 800),
            ("しょう", "章", 0, 0, 400),
            ("すこし", "少し", 0, 0, 6000),
            ("すごい", "すごい", 0, 0, 600),
            ("たべ", "食べ", 0, 0, 700),
            ("ます", "ます", 0, 0, 300),
        ],
        1,
        &[0],
    )
}

fn japanese_mixing_fixture() -> Fixture {
    let fixture = Fixture::new(JAPANESE_MIXING_FIXTURE);
    std::fs::write(
        fixture.path().join(assets::JAPANESE_MODEL),
        japanese_mixing_model(),
    )
    .unwrap();
    fixture
}

fn japanese_session(
    fixture: &Fixture,
    configure: impl FnOnce(&mut SessionOptions),
) -> (
    Session,
    Option<std::sync::Arc<crate::japanese::decoder::JapaneseDictionary>>,
) {
    // 行为断言持有已就绪的模型，避免并行用例的全局清缓存把它在首个查询前释放。
    let model = crate::japanese::decoder::JapaneseDictionary::shared(
        &fixture.path().join(assets::JAPANESE_MODEL),
    );
    let session = fixture.session_with(|options| {
        options.japanese_mixing = true;
        configure(options);
    });
    (session, model)
}

/// 列表里日文混输行的下标；没有时为 `None`，有两行就失败。
fn japanese_index(session: &Session) -> Option<usize> {
    let sources = candidate_sources(session);
    let mut rows = sources
        .iter()
        .enumerate()
        .filter(|(_, source)| **source == CandidateSource::MixedJapanese)
        .map(|(index, _)| index);
    let first = rows.next();
    assert_eq!(rows.next(), None, "{:?}", words(session));
    first
}

/// 两拍的精确词条不算精确：拼得开的 `kai`（かい）、`shou`（しょう，拗音的小写假名不单算拍）都不混日文。拼音拆不开时只有精确词条、整句不认得的 `sukoshi`（少し）给一行但不领先，进优先位置。
#[test]
fn short_exact_readings_stay_out_and_unknown_readings_do_not_lead() {
    let fixture = japanese_mixing_fixture();
    let (mut session, _japanese_model) = japanese_session(&fixture, |_| {});
    for raw in ["kai", "shou"] {
        type_text(&mut session, raw);
        assert_eq!(
            japanese_index(&session),
            None,
            "{raw}: {:?}",
            words(&session)
        );
        session.command(Command::Cancel);
    }

    type_text(&mut session, "sukoshi");
    assert_eq!(japanese_index(&session), Some(1), "{:?}", words(&session));
    assert_eq!(words(&session)[1], "少し");
}

// ---- shuangpin candidate assembly ----

fn end_trigger_modes(
    semicolon: bool,
    backtick: bool,
    uppercase: bool,
) -> crate::types::ShuangpinHelpcodeModes {
    crate::types::ShuangpinHelpcodeModes {
        direct: false,
        trigger_semicolon: semicolon,
        trigger_backtick: backtick,
        trigger_uppercase: uppercase,
        ..crate::types::ShuangpinHelpcodeModes::default()
    }
}

fn mid_modes(on: bool) -> crate::types::ShuangpinHelpcodeModes {
    crate::types::ShuangpinHelpcodeModes {
        mid_sentence: on,
        ..crate::types::ShuangpinHelpcodeModes::default()
    }
}

fn direct_modes(slash: bool, uppercase: bool) -> crate::types::ShuangpinHelpcodeModes {
    crate::types::ShuangpinHelpcodeModes {
        direct: false,
        direct_helpcode: true,
        direct_helpcode_slash: slash,
        direct_helpcode_uppercase: uppercase,
        ..crate::types::ShuangpinHelpcodeModes::default()
    }
}

/// #6034：双拼会话读同一个「拼音纠错」开关。合成词库里只有关系是词，小鹤把 guan（gr）的 r 按成邻键 f 就是 gen；自然码把 xi 的 x 按成邻键 c 就是 ci。
const SHUANGPIN_TYPO_FIXTURE: &str =
    "CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_m VALUES('mei','m','没',1000),('mei','m','美',900);\
CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_g VALUES('gen','g','跟',1000),('guan','g','关',500);\
CREATE TABLE tbl_1_x(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_x VALUES('xi','x','系',1000);\
CREATE TABLE tbl_1_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_c VALUES('ci','c','词',1000);\
CREATE TABLE tbl_2_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_g VALUES('guan''xi','gx','关系',100000);\
CREATE TABLE tbl_2_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
CREATE TABLE tbl_3_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);";

/// 生产词库里字面整句可能比纠错词更高频；纠错候选仍应出现在候选列表中，而不是只在它胜过字面整句时出现。
const SHUANGPIN_NONLEADING_TYPO_FIXTURE: &str =
    "CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_m VALUES('mei','m','没',1000000);\
CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_g VALUES('gen','g','跟',1000000),('guan','g','关',1000);\
CREATE TABLE tbl_1_x(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_x VALUES('xi','x','系',1000000);\
CREATE TABLE tbl_2_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_g VALUES('guan''xi','gx','关系',1);\
CREATE TABLE tbl_3_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);";

const QUANPIN_EXTRA_LETTER_FIXTURE: &str =
    "CREATE TABLE tbl_1_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_s VALUES('shang','s','上',1000);\
CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_h VALUES('hao','h','好',1000);\
CREATE TABLE tbl_2_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_s VALUES('shang''hao','sh','上好',10000);";

#[test]
fn quanpin_correction_consumes_extra_typed_letter() {
    let fixture = Fixture::new(QUANPIN_EXTRA_LETTER_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.autocorrect_types = crate::types::autocorrect_type::TRANSPOSITION
            | crate::types::autocorrect_type::NEIGHBOR;
    });
    type_text(&mut session, "shhanghao");
    let corrected = session
        .snapshot()
        .candidates
        .into_iter()
        .find(|item| item.word == "上好")
        .unwrap_or_else(|| panic!("{:?}", words(&session)));
    assert_eq!(corrected.corrected_from, "shhanghao");
    assert!(session.snapshot().candidate_answers_key[index_of(&session, "上好")]);

    assert_eq!(
        select_word(&mut session, "上好").commit.as_deref(),
        Some("上好")
    );
    assert_eq!(session.snapshot().preedit, "");
}

/// 双拼方案在宿主重建会话时切换。重建后的会话按新方案的编码纠错：自然码下 `mzgrci` 纠回没关系，小鹤的误触串 `mwgfxi` 不再纠；切回小鹤后反过来。
#[test]
fn a_rebuilt_session_corrects_with_its_new_profile() {
    let fixture = Fixture::new(SHUANGPIN_TYPO_FIXTURE);
    let shuangpin = |kind: ShuangpinProfileKind| {
        move |options: &mut SessionOptions| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_profile = kind;
            options.autocorrect_types = crate::types::autocorrect_type::TRANSPOSITION
                | crate::types::autocorrect_type::NEIGHBOR;
        }
    };
    for (kind, own, foreign) in [
        (ShuangpinProfileKind::Xiaohe, "mwgfxi", "mzgrci"),
        (ShuangpinProfileKind::Ziranma, "mzgrci", "mwgfxi"),
        (ShuangpinProfileKind::Xiaohe, "mwgfxi", "mzgrci"),
    ] {
        let mut session = fixture.session_with(shuangpin(kind));
        type_text(&mut session, own);
        let listed = words(&session);
        let corrected = listed.iter().position(|word| word == "没关系");
        assert!(
            corrected.is_some_and(|index| index > 0),
            "{kind:?} {own}: {listed:?}"
        );
        session.command(Command::Cancel);
        type_text(&mut session, foreign);
        assert!(
            !words(&session).contains(&"没关系".to_owned()),
            "{kind:?} {foreign}: {:?}",
            words(&session)
        );
    }
}

// ---- wubi mixed routing (overlays.md §3.3) ----

/// 同一词面在简码和全码各有一行：固定后显示行的编码换成全码，取消仍须作用于同一词面。
const WUBI_DUPLICATE_FIXTURE: &str = "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('aa','式',20),('aad','式',11);";

fn wubi_mixed(fixture: &Fixture) -> Session {
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = true;
    });
    type_text(&mut session, "gege");
    session
}

#[test]
fn fixed_positions_apply_within_each_producer_group() {
    let fixture = Fixture::new(WUBI_ROUTING_FIXTURE);
    let mut session = wubi_mixed(&fixture);
    let index = index_of(&session, "个");
    let result = session.fix_position(index, 1);
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    let listed = words(&session);
    // Slot 1 of the pinyin group, which still follows the wubi group.
    assert_eq!(listed.first().map(String::as_str), Some("工"));
    assert_eq!(listed.get(1).map(String::as_str), Some("个"));
    let stored = count(
        &fixture.journal(),
        "SELECT count(*) FROM fixed_candidate_positions WHERE value='个' AND context_key='ge''ge'",
    );
    assert_eq!(stored, 1);
}

/// 新世纪五笔读 `wubixsj` 表：同一个字的码与 86 不同（力 86 是 `lt`、新世纪是 `ent`；为 `ylyi` / `ytny`；上 `hhgg` / `hgd`），选着新世纪时出的是新世纪的码，86 的码不再出它；选着 86 时反过来。从拼音造的词也只在选着新世纪时学进 `wubixsj`。
#[test]
fn the_new_century_profile_answers_from_its_own_table() {
    const TABLES: &str = "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
        INSERT INTO tbl_1_n VALUES('nan','n','男',100);
        CREATE TABLE tbl_1_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);
        INSERT INTO tbl_1_l VALUES('li','l','力',100);
        CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
        CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER,UNIQUE(key,value));
        INSERT INTO wubi86 VALUES('lt','力',100),('llb','男',100),('ylyi','为',100),('hhgg','上',100);
        CREATE TABLE wubi98(key TEXT,value TEXT,weight INTEGER,UNIQUE(key,value));
        INSERT INTO wubi98 VALUES('ent','办',100);
        CREATE TABLE wubixsj(key TEXT,value TEXT,weight INTEGER,UNIQUE(key,value));
        INSERT INTO wubixsj VALUES('ent','力',100),('ler','男',100),('ytny','为',100),('hgd','上',100);";
    let fixture = Fixture::new(TABLES);
    let wubi = |profile: crate::WubiProfileKind| {
        fixture.session_with(|options| {
            options.scheme = SchemeType::Wubi;
            options.wubi.profile = profile;
            options.learning = false;
        })
    };
    let mut session = wubi(crate::WubiProfileKind::WubiXsj);
    for (code, word) in [("ent", "力"), ("ler", "男"), ("ytny", "为"), ("hgd", "上")] {
        type_text(&mut session, code);
        assert_eq!(words(&session), [word], "{code}");
        assert_eq!(
            select_word(&mut session, word).commit.as_deref(),
            Some(word)
        );
    }
    drop(session);
    for code in ["lt", "ylyi", "hhgg"] {
        let mut session = wubi(crate::WubiProfileKind::WubiXsj);
        type_text(&mut session, code);
        assert!(words(&session).is_empty(), "{code}: {:?}", words(&session));
    }
    let mut session = wubi(crate::WubiProfileKind::Wubi86);
    type_text(&mut session, "lt");
    assert_eq!(words(&session), ["力"]);
    let mut session = wubi(crate::WubiProfileKind::Wubi86);
    type_text(&mut session, "ent");
    assert!(words(&session).is_empty(), "{:?}", words(&session));
    drop(session);

    // 拼音造词：选着 86 时不写 `wubixsj`，选着新世纪时写，码按新世纪单字全码取（男 ler + 力 ent → leen）。
    for (profile, learned) in [
        (crate::WubiProfileKind::Wubi86, 0),
        (crate::WubiProfileKind::WubiXsj, 1),
    ] {
        let fixture = Fixture::new(TABLES);
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Quanpin;
            options.wubi.profile = profile;
            options.learning = true;
        });
        type_text(&mut session, "nanli");
        assert_eq!(
            select_word(&mut session, "男").commit.as_deref(),
            Some("男")
        );
        assert_eq!(
            select_word(&mut session, "力").commit.as_deref(),
            Some("力")
        );
        drop(session);
        assert_eq!(
            count(
                &fixture.main_db(),
                "SELECT count(*) FROM wubixsj WHERE key='leen' AND value='男力'"
            ),
            learned,
            "{profile:?}"
        );
        assert_eq!(
            count(
                &fixture.journal(),
                "SELECT count(*) FROM user_dictionary_operations WHERE dictionary='wubixsj'"
            ),
            learned,
            "{profile:?}"
        );
    }
}

/// test_runtime_isolation.cpp:500-507: a fixed-slot write the journal refuses is reported, and the list keeps the slots it had.
#[test]
fn a_rejected_fixed_slot_write_reports_and_keeps_the_snapshot() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    let result = session.fix_position(index_of(&session, "拟好"), 1);
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    assert_eq!(words(&session)[0], "拟好");
    Connection::open(fixture.journal())
        .and_then(|journal| journal.execute_batch("CREATE TRIGGER reject_fixed BEFORE INSERT ON fixed_candidate_positions BEGIN SELECT RAISE(ABORT,'fixture rejection'); END;"))
        .expect("trigger");
    let result = session.fix_position(index_of(&session, "你好"), 2);
    assert!(result.handled);
    assert_eq!(result.commit, None);
    assert_eq!(
        result.diagnostic.as_deref(),
        Some(crate::diagnostics::POSITION_NOT_PERSISTED)
    );
    let snapshot = session.snapshot();
    assert_eq!(snapshot.candidates[0].word, "拟好");
    assert_eq!(snapshot.candidates[0].fixed_position, 1);
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT count(*) FROM fixed_candidate_positions WHERE value='你好'"
        ),
        0
    );
}

/// test_wubi_mixed_input_session.cpp's fixture plus `wo`, which both producers answer: 人 from the wubi table, 我 from quanpin.
const WUBI_TAIL_FIXTURE: &str = "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',10000);\
CREATE TABLE tbl_1_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_w VALUES('wo','w','我',10000);\
CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',10000),('ni''hao','nh','拟好',9000);\
CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('wq','你好',10000),('wo','人',9000);";

/// Mixed wubi with 你好 picked out of `nihaowo`, leaving `wo` composing.
fn wubi_pinyin_tail(fixture: &Fixture) -> Session {
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = true;
    });
    type_text(&mut session, "nihaowo");
    let result = session.select(index_of(&session, "你好"));
    assert_eq!(result.commit.as_deref(), Some("你好"));
    assert_eq!(session.snapshot().preedit, "wo");
    session
}

fn schemes(session: &Session) -> Vec<(String, SchemeType)> {
    session
        .snapshot()
        .candidates
        .into_iter()
        .map(|item| (item.word.into_string(), item.scheme))
        .collect()
}

const WUBI_WILDCARD_FIXTURE: &str = "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('wqiy','你',100);\
INSERT INTO wubi86 VALUES('wqiy','伱',10);\
INSERT INTO wubi86 VALUES('abcd','合成',200);\
CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',100);";

// ---- personal learning windows (set_clock) ----

#[test]
fn a_short_pause_keeps_the_chain_and_a_long_one_breaks_it() {
    let fixture = Fixture::new(CONTEXT_FIXTURE);
    for (pause, keeps) in [(3, true), (30, false)] {
        let mut session = fixture.session();
        let clock = TestClock::install(&mut session);
        type_text(&mut session, "ni");
        assert_eq!(
            select_word(&mut session, "甲").commit.as_deref(),
            Some("甲")
        );
        assert_eq!(session.input.chain.previous.as_deref(), Some("甲"));
        clock.advance(Duration::from_secs(pause));
        type_text(&mut session, "hao");
        assert_eq!(
            session.input.chain.previous.is_some(),
            keeps,
            "pause of {pause} s"
        );
        assert_eq!(
            select_word(&mut session, "丑").commit.as_deref(),
            Some("丑")
        );
        assert_eq!(
            session.input.chain.earlier.as_deref(),
            keeps.then_some("甲"),
            "pause of {pause} s"
        );
    }
}

// ---- test_input_session.cpp ports ----

#[test]
fn segment_boundaries_per_scheme() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihaoma");
    assert_eq!(session.segment_raw_boundaries(), vec![0, 2, 5, 7]);
    session.command(Command::Cancel);
    type_text(&mut session, "ni'hao");
    assert_eq!(session.segment_raw_boundaries(), vec![0, 3, 6]);
    session.command(Command::Cancel);
    assert!(session.segment_raw_boundaries().is_empty());

    let mut shuangpin = fixture.session_with(|options| options.scheme = SchemeType::Shuangpin);
    type_text(&mut shuangpin, "nihaoma");
    assert_eq!(shuangpin.segment_raw_boundaries(), vec![0, 2, 4, 5, 7]);

    let mut wubi = fixture.session_with(|options| options.scheme = SchemeType::Wubi);
    type_text(&mut wubi, "aaaa");
    assert!(wubi.segment_raw_boundaries().is_empty());

    assert!(session.character(b'U', true).handled);
    assert!(session.segment_raw_boundaries().is_empty());
}

/// 小鹤双拼的两种字母网格。后两项是「你」的韵母 i 和「好」的声母 h 在这一网格的整组码：18 键 IO 组是 `i`、h 单独一键；14 键 UI 组是 `u`、GH 组是 `g`。
fn xiaohe_letter_grids() -> [(KeyGrid, &'static str, u8, u8); 2] {
    let fourteen = crate::nine_key_shuangpin::resolve_fourteen_key_shuangpin(
        ShuangpinProfileKind::Xiaohe,
        None,
    )
    .unwrap();
    let eighteen = crate::nine_key_shuangpin::resolve_eighteen_key_shuangpin(
        ShuangpinProfileKind::Xiaohe,
        None,
    )
    .unwrap();
    [
        (KeyGrid::FourteenKeyShuangpin(fourteen), "14 键", b'u', b'g'),
        (KeyGrid::EighteenKeyShuangpin(eighteen), "18 键", b'i', b'h'),
    ]
}

// ---- isolation between sessions (test_runtime_isolation.cpp:367-413, :447-464) ----

/// One root of test_runtime_isolation.cpp:39-85: its own `ni` rows, quick phrase, helpcode tables and Japanese model, each naming `own` so a leak from the other root shows.
fn isolation_root(own: &str, own_kanji: &str) -> Fixture {
    let fixture = Fixture::new(&format!(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','{own}',10000),('ni','n','拟',9000);\
CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO quick_parases VALUES('x','{own}短语',10);"
    ));
    let helpcodes = fixture.path().join("helpcodes");
    std::fs::write(helpcodes.join("helpcode.txt"), format!("{own}=aa\n拟=cc\n")).unwrap();
    std::fs::write(
        helpcodes.join("xiaohe_helpcode.txt"),
        format!("{own}=cc\n拟=aa\n"),
    )
    .unwrap();
    // The recorder's one-entry model (reading かな), with the entry's word swapped; both words are three UTF-8 bytes, so every offset holds.
    let model = format!(
        "MSJPDT1\u{0}\u{1}\u{0}\u{0}\u{0}\u{1}\u{0}\u{0}\u{0}\u{1}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}8\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}L\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}N\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\t\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{6}\u{0}\u{6}\u{0}\u{0}\u{0}\u{3}\u{0}\u{0}\u{0}\u{0}\u{0}\u{1}\u{0}\u{0}\u{0}\u{0}\u{0}かな{own_kanji}"
    );
    std::fs::write(fixture.path().join(assets::JAPANESE_MODEL), model).unwrap();
    fixture
}

/// Two sessions on different roots stay open together and never see each other's dictionary, online rows, helpcode table, quote pairing, quick phrases or Japanese model (test_runtime_isolation.cpp:367-413, :447-464).
#[test]
fn sessions_on_different_roots_stay_isolated() {
    let (root_a, root_b) = (isolation_root("你", "甲"), isolation_root("妮", "乙"));
    let mut a = root_a.session();
    let mut b = root_b.session();

    type_text(&mut a, "ni");
    type_text(&mut b, "ni");
    assert_eq!(words(&a)[0], "你");
    assert_eq!(words(&b)[0], "妮");
    let query = a.online_query().expect("a quanpin query");
    assert!(a.apply_online_candidates(
        &query,
        &["本会话建议".to_owned()],
        CandidateSource::CloudSuggestion
    ));
    assert!(!b.apply_online_candidates(
        &query,
        &["跨会话建议".to_owned()],
        CandidateSource::CloudSuggestion
    ));
    assert!(words(&a).contains(&"本会话建议".to_owned()));
    assert!(!words(&b).iter().any(|word| word.contains("会话建议")));
    a.command(Command::Cancel);
    b.command(Command::Cancel);

    assert!(a.set_helpcode_schema("lantian"));
    assert!(b.set_helpcode_schema("xiaohe"));
    type_text(&mut a, "niC");
    type_text(&mut b, "niC");
    assert_eq!(words(&a), ["拟", "你"]);
    assert_eq!(words(&b), ["妮", "拟"]);
    a.command(Command::Cancel);
    b.command(Command::Cancel);

    assert_eq!(a.punctuation(b'"').commit.as_deref(), Some("\u{201c}"));
    assert_eq!(b.punctuation(b'"').commit.as_deref(), Some("\u{201c}"));
    assert_eq!(a.punctuation(b'"').commit.as_deref(), Some("\u{201d}"));

    for (session, phrase) in [(&mut a, "你短语"), (&mut b, "妮短语")] {
        assert!(session.character(b'K', true).handled);
        assert!(session.character(b'x', false).handled);
        assert_eq!(words(session), [phrase]);
        session.command(Command::Cancel);
    }

    a.switch_scheme(SchemeType::JapaneseRomaji).unwrap();
    b.switch_scheme(SchemeType::JapaneseRomaji).unwrap();
    type_text(&mut a, "kana");
    type_text(&mut b, "kana");
    assert_eq!(words(&a)[0], "甲");
    assert_eq!(words(&b)[0], "乙");
}

/// test_runtime_isolation.cpp:367-413: twenty threads, each with its own session on one of two roots, read only their own root's dictionary.
#[test]
fn concurrent_sessions_read_only_their_own_dictionary() {
    let roots = [isolation_root("你", "甲"), isolation_root("妮", "乙")];
    std::thread::scope(|scope| {
        for thread in 0..20 {
            let (root, own, other) = if thread % 2 == 0 {
                (&roots[0], "你", "妮")
            } else {
                (&roots[1], "妮", "你")
            };
            scope.spawn(move || {
                let mut session = root.session();
                type_text(&mut session, "ni");
                let listed = words(&session);
                assert_eq!(listed[0], own, "thread {thread}");
                assert!(
                    !listed.iter().any(|word| word == other),
                    "thread {thread}: {listed:?}"
                );
            });
        }
    });
}

// ---- local mode fallback rows and temporary modes (overlays.md §8.1, test_temporary_input_session.cpp) ----

/// 组字里的日期时间行（#5952）用的词：每个关键词的锚定词，加上同一串字母、数字的其他读法。
const INLINE_DATE_TIME_FIXTURE: &str = "CREATE TABLE tbl_1_r(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_r VALUES('ri','r','日',100);\
CREATE TABLE tbl_2_r(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_r VALUES('ri''qi','rq','日期',500);\
CREATE TABLE tbl_2_p(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_p VALUES('pi''qi','pq','脾气',900);\
CREATE TABLE tbl_2_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_s VALUES('shou''ji','sj','手机',900),('shi''jian','sj','时间',800),('shi''jie','sj','世界',700);\
CREATE TABLE tbl_2_x(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_x VALUES('xing''qi','xq','星期',500);\
CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_n VALUES('nong''li','nl','农历',500);";

fn chaizi_session(fixture: &Fixture, configure: impl FnOnce(&mut SessionOptions)) -> Session {
    fixture.session_with(|options| {
        options.local_modes.chaizi = true;
        configure(options);
    })
}

fn chaizi_rows(session: &Session) -> Vec<(String, CandidateSource)> {
    session
        .snapshot()
        .candidates
        .into_iter()
        .map(|item| (item.word.into_string(), item.source))
        .collect()
}

// ---- construction ----

#[test]
fn invalid_options_are_refused() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut options = fixture.options();
    options.frequency.trigger_count = 0;
    assert_eq!(
        Session::new(options).err().map(|error| error.to_string()),
        Some(crate::diagnostics::INVALID_SESSION_OPTIONS.to_owned())
    );
    let mut options = fixture.options();
    options.english.minimum_prefix = 9;
    assert!(Session::new(options).is_err());
    // Both ends of each range (input_session.cpp:526-536).
    let refused = |configure: &dyn Fn(&mut SessionOptions)| {
        let mut options = fixture.options();
        configure(&mut options);
        Session::new(options).err().map(|error| error.to_string())
    };
    let invalid = Some(crate::diagnostics::INVALID_SESSION_OPTIONS.to_owned());
    assert_eq!(
        refused(&|options| options.frequency.linear_step = 0),
        invalid
    );
    assert_eq!(
        refused(&|options| options.frequency.linear_step = 11),
        invalid
    );
    assert_eq!(
        refused(&|options| options.frequency.trigger_count = 11),
        invalid
    );
    assert_eq!(
        refused(&|options| options.english.minimum_prefix = 0),
        invalid
    );
    assert_eq!(
        refused(&|options| {
            options.frequency.linear_step = 10;
            options.frequency.trigger_count = 10;
            options.english.minimum_prefix = 8;
        }),
        None
    );
    assert_eq!(refused(&|options| options.english.minimum_prefix = 1), None);
    let mut options = fixture.options();
    options.helpcode_schema = "nonsense".to_owned();
    assert!(Session::new(options).is_err());
    let mut options = fixture.options();
    options.helpcode_schema = "custom/missing".to_owned();
    assert_eq!(
        Session::new(options).err().map(|error| error.to_string()),
        Some(crate::diagnostics::UNKNOWN_HELPCODE_SCHEMA.to_owned())
    );
    let mut session = fixture.session();
    assert!(session.set_punctuation_lock(3).is_err());
    assert!(session.set_punctuation_lock(2).is_ok());
    assert!(!session.punctuation(b',').handled);
}

/// Types `keys` into a Korean session and returns what each key committed, asserting every letter is handled.
fn type_korean(session: &mut Session, keys: &str) -> Vec<Option<String>> {
    keys.bytes()
        .map(|byte| {
            let result = session.character(byte, byte.is_ascii_uppercase());
            assert!(
                result.handled,
                "{:?} of {keys:?} was not handled",
                byte as char
            );
            result.commit
        })
        .collect()
}

// ---- Korean Hanja conversion ----

/// The leading Hanja of 한 in the embedded table, in its order.
const HAN_FIRST: [&str; 3] = ["韓", "漢", "寒"];

fn korean_session(fixture: &Fixture) -> Session {
    fixture.session_with(|options| options.scheme = SchemeType::Korean)
}

fn romaja_session(fixture: &Fixture) -> Session {
    fixture.session_with(|options| {
        options.scheme = SchemeType::Korean;
        options.korean_layout = crate::KoreanLayout::Romaja;
    })
}

/// Rows in every table of the user journal, 0 when nothing ever opened it.
fn journal_rows(journal: &Path) -> i64 {
    let Ok(connection) = Connection::open(journal) else {
        return 0;
    };
    let tables: Vec<String> = connection
        .prepare("SELECT name FROM sqlite_master WHERE type='table'")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()
        })
        .unwrap_or_default();
    tables
        .iter()
        .map(|table| count(journal, &format!("SELECT count(*) FROM \"{table}\"")))
        .sum()
}

/// Types `keys` and opens the Hanja list of the syllable they leave composing.
fn open_hanja(session: &mut Session, keys: &str) {
    type_korean(session, keys);
    let opened = session.command(Command::ConvertHanja);
    assert!(
        opened.handled && opened.commit.is_none(),
        "{keys}: {opened:?}"
    );
}

#[test]
fn convert_hanja_is_named_for_the_golden_scenarios() {
    assert_eq!(Command::from_u8(11), Some(Command::ConvertHanja));
    assert_eq!(
        Command::from_name("ConvertHanja"),
        Some(Command::ConvertHanja)
    );
    assert_eq!(Command::ConvertHanja.name(), "ConvertHanja");
    assert_eq!(Command::from_u8(12), Some(Command::ConversionLeft));
    assert_eq!(
        Command::from_name("ConversionRight"),
        Some(Command::ConversionRight)
    );
    assert_eq!(
        Command::from_u8(14),
        Some(Command::CommitRawWithoutLearning)
    );
    assert_eq!(
        Command::from_name("CommitRawWithoutLearning"),
        Some(Command::CommitRawWithoutLearning)
    );
    assert_eq!(Command::from_u8(15), None);
}

// ---- expression, command and mention modes ----

fn generated_modes_session(fixture: &Fixture) -> Session {
    let mut session = fixture.session_with(|options| {
        options.local_modes.expression = true;
        options.local_modes.command = true;
        options.local_modes.mention = true;
        options.command_table = vec![crate::types::CommandTableEntry {
            trigger: "sig".to_owned(),
            title: "签名".to_owned(),
            template: "张三 {date}".to_owned(),
        }];
        options.mention_entries = vec![
            crate::types::MentionEntry {
                phone: String::new(),
                text: "张三".to_owned(),
                key: "zhang'san".to_owned(),
            },
            crate::types::MentionEntry {
                phone: String::new(),
                text: "深圳市".to_owned(),
                key: "shen'zhen'shi".to_owned(),
            },
        ];
    });
    TestClock::install(&mut session);
    session
}

/// 进入符号模式并打出 `typed`，返回候选。
fn symbol_mode_rows(fixture: &Fixture, typed: &str) -> Vec<String> {
    let mut session = fixture.session();
    assert!(session.character(b'S', true).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::Symbol);
    type_text(&mut session, typed);
    session
        .snapshot()
        .candidates
        .iter()
        .map(|item| item.word.to_string())
        .collect()
}

// ---- 脚本插件的 `/` 指令 ----

fn plugin_command(trigger: &str, title: &str) -> crate::types::PluginCommand {
    crate::types::PluginCommand {
        trigger: trigger.to_owned(),
        title: title.to_owned(),
        extended: false,
    }
}

fn plugin_commands() -> Vec<crate::types::PluginCommand> {
    vec![plugin_command("uuid", "UUID"), plugin_command("cz", "拆字")]
}

fn plugin_rows(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter()
        .map(|(text, note)| ((*text).to_owned(), (*note).to_owned()))
        .collect()
}

fn plugin_session(fixture: &Fixture, configure: impl FnOnce(&mut SessionOptions)) -> Session {
    let mut session = fixture.session_with(|options| {
        options.local_modes.command = true;
        options.plugin_commands = plugin_commands();
        configure(options);
    });
    TestClock::install(&mut session);
    session
}

/// 打 `/uuid`：引擎自己不列行，只有兜底行，并且要宿主去问插件。
fn open_uuid(session: &mut Session) -> crate::types::PluginCommandQuery {
    assert!(session.character(b'/', false).handled);
    type_text(session, "uuid");
    assert_eq!(words(session), ["/uuid"]);
    assert_eq!(candidate_sources(session), [CandidateSource::Fallback]);
    session
        .plugin_command_query()
        .expect("a plugin command query")
}

// ---- Vietnamese ----

// ---- 藏文 ----

fn tibetan_session(fixture: &Fixture) -> Session {
    fixture.session_with(|options| options.scheme = SchemeType::Tibetan)
}

/// A `msime-cantonese.db` with the rows the Cantonese session tests read, written with the shipped schema.
fn cantonese_dictionary(directory: &Path) -> PathBuf {
    use crate::language_dictionary::{FORMAT_VERSION, METADATA_FORMAT_VERSION, SCHEMA};
    let path = directory.join("msime-cantonese.db");
    let connection = Connection::open(&path).expect("msime-cantonese.db");
    connection.execute_batch(SCHEMA).expect("cantonese schema");
    connection
        .execute(
            "INSERT INTO metadata VALUES (?1, ?2)",
            (METADATA_FORMAT_VERSION, FORMAT_VERSION.to_string()),
        )
        .expect("cantonese metadata");
    connection
        .execute_batch(
            "INSERT INTO syllables VALUES ('nei'),('hou'),('ngo'),('ngoi'),('oi'),('i'),('ming');\
             INSERT INTO entries VALUES ('nei hou','你好',900),('nei hou','妳好',40),('nei','你',5000),('nei','妳',300),('hou','好',4000),('hou','號',500),('ngo','我',6000),('oi','愛',2500),('i','衣',1000),('ngoi','外',1000),('ming','名',1000);",
        )
        .expect("cantonese rows");
    path
}

/// Every table of a database with its row count, to show that nothing was written.
fn table_counts(path: &Path) -> Vec<(String, i64)> {
    if !path.exists() {
        return Vec::new();
    }
    let connection = Connection::open(path).expect("database");
    let tables: Vec<String> = connection
        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| row.get(0))
                .and_then(|rows| rows.collect())
        })
        .expect("tables");
    tables
        .into_iter()
        .map(|table| {
            let count = connection
                .query_row(&format!("SELECT count(*) FROM \"{table}\""), [], |row| {
                    row.get(0)
                })
                .expect("count");
            (table, count)
        })
        .collect()
}

/// 测试用的输出转换：只认夹具里的繁体字，代替宿主的繁转简。
fn synthetic_cantonese_simplification(text: &str) -> String {
    text.replace('妳', "你")
        .replace('號', "号")
        .replace('愛', "爱")
}

fn cantonese_learning_options(
    cantonese: &Path,
    mode: FrequencyAdjustmentMode,
) -> impl Fn(&mut SessionOptions) + '_ {
    move |options: &mut SessionOptions| {
        options.scheme = SchemeType::Cantonese;
        options.cantonese_dictionary = cantonese.to_path_buf();
        options.learning = true;
        options.frequency = FrequencyAdjustmentOptions {
            mode,
            trigger_count: 1,
            linear_step: 1,
        };
    }
}

fn cantonese_journal_rows(fixture: &Fixture) -> Vec<(String, String, i64, bool)> {
    let connection = Connection::open(fixture.journal()).expect("journal");
    connection
        .prepare(
            "SELECT key,value,weight,user_inserted FROM user_dictionary_operations WHERE dictionary='cantonese' AND operation='upsert' ORDER BY key,value",
        )
        .and_then(|mut statement| {
            statement
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get::<_, i64>(3)? != 0))
                })
                .and_then(|rows| rows.collect())
        })
        .expect("cantonese rows")
}

/// 合成的 `msime-stroke.db`（`stroke::fixture`），用共享的 schema 写成。
fn stroke_dictionary(directory: &Path) -> PathBuf {
    let path = directory.join("msime-stroke.db");
    crate::stroke::fixture::build(&path);
    path
}

fn stroke_session(fixture: &Fixture) -> Session {
    fixture.session_with(|options| {
        options.scheme = SchemeType::Stroke;
        options.stroke_dictionary = stroke_dictionary(fixture.path());
    })
}

/// A `msime-zhuyin.db` with the rows the Zhuyin session tests read, written with the shipped schema.
fn zhuyin_dictionary(directory: &Path) -> PathBuf {
    use crate::language_dictionary::{FORMAT_VERSION, METADATA_FORMAT_VERSION, SCHEMA};
    let path = directory.join("msime-zhuyin.db");
    let connection = Connection::open(&path).expect("msime-zhuyin.db");
    connection.execute_batch(SCHEMA).expect("zhuyin schema");
    connection
        .execute(
            "INSERT INTO metadata VALUES (?1, ?2)",
            (METADATA_FORMAT_VERSION, FORMAT_VERSION.to_string()),
        )
        .expect("zhuyin metadata");
    connection
        .execute_batch(
            "INSERT INTO syllables VALUES ('ㄋㄧˇ'),('ㄌㄧˇ'),('ㄏㄠˇ'),('ㄊㄞˊ'),('ㄨㄢ');\
             INSERT INTO entries VALUES ('ㄋㄧˇ','你',1000),('ㄋㄧˇ','妳',300),('ㄌㄧˇ','李',1200),('ㄏㄠˇ','好',2000),('ㄏㄠˇ','郝',10),('ㄋㄧˇ ㄏㄠˇ','你好',500),('ㄊㄞˊ','台',900),('ㄊㄞˊ','臺',400),('ㄨㄢ','彎',500),('ㄨㄢ','灣',300),('ㄊㄞˊ ㄨㄢ','臺灣',800),('ㄊㄞˊ ㄨㄢ','台灣',600);",
        )
        .expect("zhuyin rows");
    path
}

fn zhuyin_session(fixture: &Fixture) -> Session {
    fixture.session_with(|options| {
        options.scheme = SchemeType::Zhuyin;
        options.zhuyin_dictionary = zhuyin_dictionary(fixture.path());
    })
}

/// 小鹤双拼 `zj`（zan）的合成词库：`ordinary` 个单字读 zan，权重递减，第一个是 U+4E00；再加 `phrases` 里编码为 `zj` 的快捷短语（权重递减，组内按这个顺序排）。#9702 实测这个码有 83 个普通候选。
fn zan_fixture(ordinary: usize, phrases: &[&str]) -> Fixture {
    let mut sql = String::from("CREATE TABLE tbl_1_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);");
    for index in 0..ordinary {
        let word = char::from_u32(0x4E00 + index as u32).unwrap();
        sql.push_str(&format!(
            "INSERT INTO tbl_1_z VALUES('zan','z','{word}',{});",
            10_000 - index
        ));
    }
    sql.push_str("CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);");
    for (index, phrase) in phrases.iter().enumerate() {
        sql.push_str(&format!(
            "INSERT INTO quick_parases VALUES('zj','{phrase}',{});",
            100 - index
        ));
    }
    Fixture::new(&sql)
}

fn zan_session(fixture: &Fixture, page: usize, frequency: FrequencyAdjustmentMode) -> Session {
    fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
        options.helpcode = false;
        options.quick_phrase_candidates = true;
        options.quick_phrase_frequency = true;
        options.frequency = FrequencyAdjustmentOptions {
            mode: frequency,
            trigger_count: 1,
            linear_step: 1,
        };
        options.first_page_rows = page;
        options.personal_context = false;
    })
}

/// 快捷短语组在列表里的起点。
fn quick_phrase_group_at(session: &Session) -> usize {
    session
        .snapshot()
        .candidates
        .iter()
        .position(|item| item.source == CandidateSource::QuickPhrase)
        .expect("quick phrase group")
}

// ---- 网址模式 ----

/// 五笔码表里 `www` 是“众”的简码，`http` 没有词。
const URL_WUBI_FIXTURE: &str = "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('www','众',100);";

fn wubi_session(fixture: &Fixture) -> Session {
    fixture.session_with(|options| options.scheme = SchemeType::Wubi)
}

/// 依次送入网址的各个字符：字母和数字走 `character`，符号走 `punctuation`，与宿主把符号报成标点时一样。
fn type_url(session: &mut Session, text: &str) {
    for byte in text.bytes() {
        let result = if byte.is_ascii_alphanumeric() {
            session.character(byte, byte.is_ascii_uppercase())
        } else {
            session.punctuation(byte)
        };
        assert!(
            result.handled && result.commit.is_none(),
            "{:?} of {text:?}: {result:?}",
            byte as char
        );
    }
}

/// 网址模式里补全了邮箱后缀或顶级域名的行：整段网址那一行之后的全部行。
fn url_completions(session: &Session) -> Vec<String> {
    words(session).split_off(1)
}

/// 中 outweighs 总 the way it does in the shipped dictionary, and 西安 is a word while 先 is a character.
const GLIDE_FIXTURE: &str = "CREATE TABLE tbl_1_z(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_1_z VALUES('zhong','z','中',7680869),('zong','z','总',1273655);\
CREATE TABLE tbl_1_x(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_1_x VALUES('xi','x','西',1000000),('xian','x','先',2000000);\
CREATE TABLE tbl_1_a(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_1_a VALUES('an','a','安',900000);\
CREATE TABLE tbl_2_x(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_2_x VALUES('xi''an','xa','西安',300000);";

fn glide(session: &mut Session, word: &str) -> crate::types::KeyResult {
    use crate::pinyin::glide::tests::{keyboard, stroke};
    session.glide(&keyboard(), &stroke(word, 0.1, &[]))
}

/// 只出单字：全拼列表里只剩单字（不含汉字的 `GitHub` 照旧），选一个字上屏一个字，剩下的拼写接着出单字；九宫格从同一个选项拿到开关。
#[test]
fn single_character_only_offers_one_character_at_a_time() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    assert!(words(&session).contains(&"你好".to_owned()));
    session.command(Command::Cancel);

    let mut session = fixture.session_with(|options| options.single_character_only = true);
    type_text(&mut session, "nihao");
    assert_eq!(words(&session), ["GitHub", "你"]);
    assert_eq!(
        select_word(&mut session, "你").commit.as_deref(),
        Some("你")
    );
    assert_eq!(session.snapshot().editing_text, "hao");
    assert_eq!(words(&session), ["好"]);
    assert_eq!(
        select_word(&mut session, "好").commit.as_deref(),
        Some("好")
    );
    assert!(session.snapshot().editing_text.is_empty());

    let mut session = fixture.session_with(|options| options.single_character_only = true);
    session.set_nine_key_enabled(true);
    type_text(&mut session, "64426");
    assert_eq!(words(&session), ["GitHub", "你"]);
}

// ---- 拆不成音节的输入只剩表情行，云占位席位不占首位（#11896） ----

// ---- 打拼音出符号（local/symbol_candidates.rs） ----

/// 正负（zheng'fu）排在 政府 后面；大于 供部分选择后再选符号；派（pai）可以由 pa 加辅助码 I 拼出。
const SYMBOL_FIXTURE: &str = "CREATE TABLE tbl_1_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_z VALUES('zheng','z','正',300),('zheng','z','政',200);\
CREATE TABLE tbl_1_f(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_f VALUES('fu','f','负',300),('fu','f','府',200);\
CREATE TABLE tbl_1_d(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_d VALUES('da','d','大',300);\
CREATE TABLE tbl_1_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_y VALUES('yu','y','于',300);\
CREATE TABLE tbl_1_p(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_p VALUES('pai','p','派',300),('pa','p','怕',300);\
INSERT INTO tbl_1_p VALUES('ping','p','平',300);\
CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_m VALUES('mi','m','米',300);\
CREATE TABLE tbl_2_p(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_p VALUES('ping''mi','pm','平米',500);\
CREATE TABLE tbl_2_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_z VALUES('zheng''fu','zf','政府',1000),('zheng''fu','zf','正负',500);\
CREATE TABLE tbl_2_d(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_d VALUES('da''yu','dy','大于',900);\
CREATE TABLE tbl_4_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);";

fn symbol_session(fixture: &Fixture, configure: impl FnOnce(&mut SessionOptions)) -> Session {
    fixture.session_with(|options| {
        options.expressive.symbol_candidates = true;
        configure(options);
    })
}

/// 列表里文字为 `symbol` 的符号行（来源 Emoji）的位置。
fn symbol_index(session: &Session, symbol: &str) -> Option<usize> {
    session
        .snapshot()
        .candidates
        .iter()
        .position(|item| item.source == CandidateSource::Emoji && item.word == symbol)
}

// ---- 整句改字（session/conversion.rs） ----

/// 「woqubeijing」的首选整句是「我去背景」，想要的「我去北京」不在候选里。
const CONVERSION_FIXTURE: &str =
    "CREATE TABLE tbl_1_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_w VALUES('wo','w','我',9000);\
CREATE TABLE tbl_1_q(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_q VALUES('qu','q','去',9000);\
CREATE TABLE tbl_1_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_b VALUES('bei','b','被',9000);\
INSERT INTO tbl_1_b VALUES('bei','b','北',5000);\
INSERT INTO tbl_1_b VALUES('bei','b','背',4000);\
CREATE TABLE tbl_1_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_j VALUES('jing','j','经',9000);\
INSERT INTO tbl_1_j VALUES('jing','j','京',3000);\
INSERT INTO tbl_1_j VALUES('jing','j','景',2000);\
CREATE TABLE tbl_2_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_b VALUES('bei''jing','bj','背景',30000);\
INSERT INTO tbl_2_b VALUES('bei''jing','bj','北京',20000);\
CREATE TABLE tbl_2_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
CREATE TABLE tbl_4_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);";

fn conversion_session(fixture: &Fixture) -> Session {
    let mut session = fixture.session_with(|options| options.personal_context = false);
    type_text(&mut session, "woqubeijing");
    assert_eq!(words(&session)[0], "我去背景");
    session
}

/// #6888 的 AI 回答：读音 ni 有四个本地候选。
const AI_ANSWER_FIXTURE: &str = "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',100),('ni','n','拟',90),('ni','n','妮',80),('ni','n','倪',70);";

fn sources(session: &Session) -> Vec<(String, CandidateSource)> {
    session
        .snapshot()
        .candidates
        .into_iter()
        .map(|item| (item.word.into_string(), item.source))
        .collect()
}

/// 不再有 AI 占位行：等回答时列表里只有本地候选，第 2 位就是第二个本地候选。
#[test]
fn no_ai_placeholder_is_ever_inserted() {
    let fixture = Fixture::new(AI_ANSWER_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "n");
    session.character(b'i', false);
    assert!(session
        .online_query()
        .is_some_and(|query| query.ai_eligible));
    assert_eq!(
        sources(&session),
        [
            ("你".to_owned(), CandidateSource::Database),
            ("拟".to_owned(), CandidateSource::Database),
            ("妮".to_owned(), CandidateSource::Database),
            ("倪".to_owned(), CandidateSource::Database),
        ]
    );
}

// ---- 引号与方头括号样式 ----

const CORNER_HOLLOW: crate::punctuation::PunctuationMarks = crate::punctuation::PunctuationMarks {
    quotes: crate::punctuation::QuoteMarks::Corner,
    brackets: crate::punctuation::BracketMarks::Hollow,
    enumeration_comma_backslash: true,
    enumeration_comma_slash: false,
    preserve_english: crate::punctuation::PreservedEnglish::NONE,
};

/// 五笔 14 键：拼音主词库给词频，码表与它同在一个工作副本里。
const WUBI_GRID_FIXTURE: &str = "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',3000000);\
CREATE TABLE tbl_1_d(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_d VALUES('duo','d','多',1500000);\
CREATE TABLE tbl_1_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_c VALUES('cong','c','从',1400000);\
CREATE TABLE tbl_1_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_w VALUES('wo','w','我',9000000);\
CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('q','我',20),('w','人',20),('qq','多',20),('qw','欠',10),('wq','你',10),('ww','从',10),\
('wqiy','你',20),('qqiy','铄',20),('x','经',20),('xxxx','纟',10);";

fn wubi_grid_session(fixture: &Fixture, configure: impl FnOnce(&mut SessionOptions)) -> Session {
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        configure(options);
    });
    session.set_key_grid(Some(KeyGrid::FourteenKey));
    session
}

fn grid_type(session: &mut Session, letters: &[u8]) {
    for &letter in letters {
        assert!(
            session.grid_key(letter).handled,
            "{:?} was not handled",
            char::from(letter)
        );
    }
}

#[path = "tests/composition/caret_suffix.rs"]
mod caret_suffix;
#[path = "tests/composition/component_filter.rs"]
mod component_filter;
#[path = "tests/schemes/grid_exact.rs"]
mod grid_exact;
#[path = "tests/schemes/grid_helpcode.rs"]
mod grid_helpcode;
mod lifecycle;
#[path = "tests/ranking/offensive_placement.rs"]
mod offensive_placement;
#[path = "tests/ranking/prediction_pool.rs"]
mod prediction_pool;
#[path = "tests/composition/raw_commit.rs"]
mod raw_commit;
#[path = "tests/composition/super_jianpin_slash.rs"]
mod super_jianpin_slash;
#[path = "tests/schemes/wubi_run.rs"]
mod wubi_run;

#[path = "tests/ranking/candidates.rs"]
mod candidates;
#[path = "tests/schemes/cantonese_output.rs"]
mod cantonese_output;
#[path = "tests/composition/caret.rs"]
mod caret;
mod command_mode;
#[path = "tests/composition/composition_state.rs"]
mod composition_state;
mod english;
#[path = "tests/schemes/grid.rs"]
mod grid;
#[path = "tests/composition/helpcode.rs"]
mod helpcode;
#[path = "tests/schemes/japanese.rs"]
mod japanese;
#[path = "tests/schemes/languages.rs"]
mod languages;
#[path = "tests/ranking/learning.rs"]
mod learning;
mod local_modes;
#[path = "tests/ranking/online.rs"]
mod online;
#[path = "tests/schemes/shuangpin.rs"]
mod shuangpin;
#[path = "tests/composition/spelling.rs"]
mod spelling;
mod url_and_date;
#[path = "tests/schemes/wubi_input.rs"]
mod wubi_input;
