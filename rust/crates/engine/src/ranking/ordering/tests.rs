#[test]
fn only_third_person_pronouns_may_differ() {
    assert!(super::differs_only_in_third_person(
        "你记得跟她说谢谢",
        "你记得跟他说谢谢"
    ));
    assert!(super::differs_only_in_third_person("它不让碰", "她不让碰"));
    // 同一条读法不算「只差代词」。
    assert!(!super::differs_only_in_third_person("他说", "他说"));
    // 别的字不同、字数不同都不算。
    assert!(!super::differs_only_in_third_person("他说谢谢", "她说射射"));
    assert!(!super::differs_only_in_third_person("他说", "他说了"));
    assert!(!super::differs_only_in_third_person("他们", "你们"));
}

use super::*;

fn row(text: &str, source: u8) -> OrderRow<'_> {
    OrderRow {
        text,
        source,
        answers_key: true,
        corrected: false,
    }
}

/// 只给「目标」高分的打分器，报 `pool` 作整句池。
struct Favouring {
    target: &'static str,
    pool: usize,
}

impl CandidateScorer for Favouring {
    fn context_length(&self) -> usize {
        64
    }

    fn log_probabilities(&mut self, _context: &str, candidates: &[&str]) -> Vec<f32> {
        candidates
            .iter()
            .map(|text| if *text == self.target { 0.0 } else { -9.0 })
            .collect()
    }

    fn sentence_pool(&self) -> usize {
        self.pool
    }
}

/// 静态证据分支比较几条跟着整句池走：池 0 或 9 只比较前九条，排在第 12 条的读法挑不上；池 12 时挑得上。`rerank_pick` 用打分器报的池，`rerank_pick_within` 用调用方给的（键位网格上传 0）。
#[test]
fn the_static_comparison_covers_the_sentence_pool() {
    const TEXTS: [&str; 12] = [
        "甲", "乙", "丙", "丁", "戊", "己", "庚", "辛", "壬", "癸", "子", "丑",
    ];
    let rows: Vec<OrderRow<'_>> = TEXTS.iter().map(|text| row(text, LATTICE_SOURCE)).collect();
    let evidence: Vec<Option<StaticEvidence>> = (0..TEXTS.len())
        .map(|index| {
            Some(StaticEvidence {
                log_prob_milli_nats: -1000 - 100 * index as i64,
                characters: 1,
            })
        })
        .collect();
    let scored = ScoredOrderRows::new(rows.as_slice(), &evidence);
    let scorer = |pool| Favouring {
        target: "丑", pool
    };
    assert_eq!(rerank_pick(&mut scorer(0), "", 0, false, &scored), None);
    assert_eq!(rerank_pick(&mut scorer(9), "", 0, false, &scored), None);
    assert_eq!(
        rerank_pick(&mut scorer(12), "", 0, false, &scored),
        Some(11)
    );
    assert_eq!(
        rerank_pick_within(&mut scorer(12), "", 0, false, &scored, 0),
        None
    );
    // 第九条以内的读法不论池多大都在比较里。
    let mut early = Favouring {
        target: "壬",
        pool: 0,
    };
    assert_eq!(rerank_pick(&mut early, "", 0, false, &scored), Some(8));
}

#[test]
fn rerank_context_that_fits_is_handed_over_whole() {
    // Short contexts are what the sentence eval measured, so they must reach the model untouched.
    assert_eq!(rerank_context("你好世界", 64, 10), "你好世界");
    assert_eq!(rerank_context("", 64, 10), "");
}

#[test]
fn rerank_context_holds_still_while_a_candidate_grows() {
    // A long context used to slide by one character per keystroke, which made the reranker rerun its prefix every time.
    let context: String = "今天天气很好我们一起去公园散步".repeat(8);
    let windows: Vec<&str> = (1..=40)
        .map(|longest| rerank_context(&context, 64, longest))
        .collect();
    let mut distinct = windows.clone();
    distinct.dedup();
    assert!(
        distinct.len() <= 64 / RERANK_CONTEXT_STEP + 1,
        "{}",
        distinct.len()
    );
    for (longest, window) in (1..=40).zip(&windows) {
        let count = window.chars().count();
        assert!(count + longest < 64, "longest {longest} kept {count}");
        assert_eq!(count % RERANK_CONTEXT_STEP, 0);
        // Always the most recent text, never the start of it.
        assert!(context.ends_with(window));
    }
}

#[test]
fn rerank_context_cuts_on_a_character_boundary_and_can_empty() {
    let context = "a中b文".repeat(40);
    let window = rerank_context(&context, 64, 20);
    assert_eq!(window.chars().count(), 32);
    assert!(context.ends_with(window));
    // A candidate that fills the window leaves no room, and the answer is an empty context rather than a panic.
    assert_eq!(rerank_context(&context, 64, 70), "");
}

#[test]
fn rerank_context_length_ignores_candidates_beyond_model_budget() {
    let rows = [
        row("甲", LATTICE_SOURCE),
        row("乙", LATTICE_SOURCE),
        row("丙", LATTICE_SOURCE),
        row("丁", LATTICE_SOURCE),
        row("戊", LATTICE_SOURCE),
        row("己", LATTICE_SOURCE),
        row("庚", LATTICE_SOURCE),
        row("辛", LATTICE_SOURCE),
        row("壬", LATTICE_SOURCE),
        row("这是没有进入模型比较集合的长候选", LATTICE_SOURCE),
    ];
    assert_eq!(
        longest_rerank_candidate(&rows, &|row| row.answers_key, STATIC_RERANK_LIMIT),
        1
    );
}

#[test]
fn in_place_order_applies_candidate_permutations() {
    let mut values = vec!["zero", "one", "two", "three", "four"];
    apply_order(&mut values, &[2, 4, 1, 0, 3]);
    assert_eq!(values, vec!["two", "four", "one", "zero", "three"]);
}

#[test]
fn in_place_order_preserves_ownership_and_storage_boundaries() {
    struct Value(usize);
    for count in [0, 1, 127, 128, 129, 256, 8192] {
        let mut order: Vec<usize> = (0..count).collect();
        if count > 1 {
            order[1..].rotate_left(1);
        }
        let mut values: Vec<Value> = (0..count).map(Value).collect();
        let pointer = values.as_ptr();
        let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
            apply_order(&mut values, &order);
        });
        assert_eq!(values.as_ptr(), pointer);
        assert!(allocations <= usize::from(count > 128));
        assert_eq!(
            values.iter().map(|value| value.0).collect::<Vec<_>>(),
            order
        );
    }
    let mut values: Vec<usize> = (0..8192).collect();
    let order = values.clone();
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        apply_order(&mut values, &order);
    });
    assert_eq!(values, order);
    assert_eq!(allocations, 0);
}

#[test]
fn in_place_order_matches_every_small_permutation() {
    fn visit(order: &mut [usize], start: usize) {
        if start == order.len() {
            let mut values: Vec<usize> = (0..order.len()).collect();
            apply_order(&mut values, order);
            assert_eq!(values, order);
            return;
        }
        for next in start..order.len() {
            order.swap(start, next);
            visit(order, start + 1);
            order.swap(start, next);
        }
    }
    for count in 0..=7 {
        visit(&mut (0..count).collect::<Vec<_>>(), 0);
    }
}

#[test]
#[ignore = "长循环的配对计时，需在空闲主机上显式运行"]
fn long_candidate_permutations_have_linear_scaling() {
    use std::hint::black_box;
    use std::time::Instant;

    fn elapsed(count: usize) -> u128 {
        let order: Vec<usize> = std::iter::once(0)
            .chain(2..count)
            .chain(std::iter::once(1))
            .collect();
        let mut values: Vec<usize> = (0..count).collect();
        apply_order(&mut values, &order);
        assert_eq!(values, order);
        let begin = Instant::now();
        for _ in 0..32768 / count {
            apply_order(black_box(&mut values), black_box(&order));
        }
        black_box(values);
        begin.elapsed().as_nanos()
    }
    // 两种长度处理相同总行数；交替先后顺序取中位数，预算留出主机噪声。
    let mut small = Vec::new();
    let mut large = Vec::new();
    for round in 0..5 {
        if round % 2 == 0 {
            small.push(elapsed(128));
            large.push(elapsed(8192));
        } else {
            large.push(elapsed(8192));
            small.push(elapsed(128));
        }
    }
    small.sort_unstable();
    large.sort_unstable();
    eprintln!(
        "permutation_equal_rows_small_ns={} large_ns={}",
        small[2], large[2]
    );
    assert!(
        large[2] <= small[2] * 16,
        "同等总行数的长排列成本过高: {large:?} / {small:?}"
    );
}

/// Only `CandidateSource::Generated` names alternative readings of one key. Every other source
/// is plural by design — English words, emoji, kaomoji, quick phrases, AI suggestions — and an
/// earlier version of this rule kept one of each and dropped the rest.
#[test]
fn one_lattice_row_needs_no_temporary_order_allocations() {
    let rows = [row("你好", LATTICE_SOURCE), row("你", 0)];
    let (order, allocations) =
        crate::ime::personal_rerank::allocations::count(|| runner_up_order(0, &rows));
    assert_eq!(order, None);
    assert_eq!(allocations, 0);
}

#[test]
fn short_rerank_texts_need_no_temporary_heap_state() {
    let rows = [row("你好", LATTICE_SOURCE), row("倪好", LATTICE_SOURCE)];
    let (summary, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        with_row_texts(&rows, |texts| (texts.len(), texts[0], texts[1]))
    });
    assert_eq!(summary, (2, "你好", "倪好"));
    assert_eq!(allocations, 0);
}

#[test]
fn static_rerank_inputs_need_no_temporary_heap_state() {
    let rows = [row("甲", LATTICE_SOURCE), row("乙", LATTICE_SOURCE)];
    let scores = [
        Some(StaticEvidence {
            log_prob_milli_nats: -1000,
            characters: 1,
        }),
        Some(StaticEvidence {
            log_prob_milli_nats: -2000,
            characters: 1,
        }),
    ];
    let scored = ScoredOrderRows::new(&rows, &scores);
    let (summary, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        let mut considered = [0; STATIC_RERANK_LIMIT];
        let mut statik = [0.0; STATIC_RERANK_LIMIT];
        let mut subset = [""; STATIC_RERANK_LIMIT];
        let count = fill_static_rerank_inputs(
            &scored,
            |row| row.answers_key,
            &mut considered,
            &mut statik,
            &mut subset,
        );
        (count, considered[0], considered[1], statik[0], subset[1])
    });
    assert_eq!(summary, (Some(2), 0, 1, -1.0, "乙"));
    assert_eq!(allocations, 0);
}

#[test]
fn only_the_lattice_source_is_treated_as_alternative_readings() {
    assert_eq!(LATTICE_SOURCE, 8);
    for plural in [2u8, 3, 4, 5, 6, 7] {
        assert_ne!(LATTICE_SOURCE, plural);
    }
}

#[test]
fn engine_order_is_built_only_when_missing() {
    let mut engine_order = Vec::new();
    ensure_engine_order(&mut engine_order, 3);
    assert_eq!(engine_order, vec![0, 1, 2]);
    // 已经是这一轮的映射时保持原样，不重置成恒等排列。
    engine_order.swap(0, 2);
    ensure_engine_order(&mut engine_order, 3);
    assert_eq!(engine_order, vec![2, 1, 0]);
}

#[test]
fn rotate_to_front_keeps_the_rest_in_order() {
    let mut items = vec!["a", "b", "c", "d"];
    rotate_to_front(&mut items, 2);
    assert_eq!(items, vec!["c", "a", "b", "d"]);
}

#[test]
fn only_korean_keeps_its_table_order() {
    let korean = SchemeType::Korean as u8;
    assert!(!reorders_candidates(korean));
    for ordinal in (0..=u8::MAX).filter(|&ordinal| ordinal != korean) {
        if let Some(scheme) = SchemeType::from_u8(ordinal) {
            assert_eq!(reorders_candidates(ordinal), scheme.holds_phrase_progress());
        }
    }
    // 刷新失败时的占位快照不对应任何方案，照旧允许重排。
    assert!(reorders_candidates(255));
}

#[test]
fn only_shuangpin_corrections_stay_behind() {
    let shuangpin = SchemeType::Shuangpin as u8;
    assert!(!corrections_may_lead(shuangpin));
    for ordinal in (0..=u8::MAX).filter(|&ordinal| ordinal != shuangpin) {
        assert!(corrections_may_lead(ordinal), "{ordinal}");
    }
}

#[test]
fn long_sentences_keep_three_readings_after_the_first() {
    // 第一条整句留在原位，其后两条紧跟着，其余整句挪到末尾；非整句来源保持相对顺序。
    let rows = [
        row("今天天气", LATTICE_SOURCE),
        row("今天", 0),
        row("金天天气", LATTICE_SOURCE),
        row("今天添气", LATTICE_SOURCE),
        row("今添天气", LATTICE_SOURCE),
        row("金", 0),
    ];
    assert_eq!(runner_up_order(0, &rows), Some(vec![0, 2, 3, 1, 5, 4]));
}

#[test]
fn two_character_readings_keep_only_the_first() {
    let rows = [
        row("你好", LATTICE_SOURCE),
        row("倪好", LATTICE_SOURCE),
        row("你", 0),
    ];
    assert_eq!(runner_up_order(0, &rows), Some(vec![0, 2, 1]));
}

/// wenjian：首条读法是两字的 wen'jian，整句池把另一种切分 wen'ji'an 的三字读法放在主切分整句的座位上。降位后它们不再排在读满整串的词库词前面：排在最前的「问及按」坐到最后一个整串词库词「稳健」之后，其余挪到表尾。
#[test]
fn readings_of_another_segmentation_go_behind_the_words() {
    let partial = |text| OrderRow {
        answers_key: false,
        ..row(text, 0)
    };
    let rows = [
        row("文件", 0),
        row("问间", LATTICE_SOURCE),
        row("问及按", LATTICE_SOURCE),
        row("文集按", LATTICE_SOURCE),
        partial("文件夹"),
        row("稳健", 0),
        row("问见", LATTICE_SOURCE),
        partial("文"),
    ];
    assert_eq!(
        runner_up_order_pooled(0, &rows, &[], 32),
        Some(vec![0, 1, 4, 5, 2, 7, 3, 6])
    );
    // 五笔混输拼音走同一个全拼引擎，同一条规则。
    assert_eq!(
        runner_up_order_pooled(SchemeType::Wubi as u8, &rows, &[], SENTENCE_POOL),
        Some(vec![0, 1, 4, 5, 2, 7, 3, 6])
    );
    // 没有整句池时引擎没挪过座位，照旧只按字数认：三字读法留在原位。
    assert_eq!(
        runner_up_order(0, &rows),
        Some(vec![0, 1, 2, 3, 4, 5, 7, 6])
    );
    assert_eq!(
        runner_up_order_pooled(0, &rows, &[], 6),
        runner_up_order(0, &rows)
    );
    // 双拼不走全拼引擎的整句池。
    let shuangpin = SchemeType::Shuangpin as u8;
    assert_eq!(
        runner_up_order_pooled(shuangpin, &rows, &[], 32),
        runner_up_order(shuangpin, &rows)
    );
}

/// wuliji：首条读法三个字，后面留的两条只从同一种切分的读法里取。另一种切分排在最前的读法后面没有读满整串的词库词时留在原位，其余挪到表尾。
#[test]
fn kept_readings_come_from_the_leading_segmentation() {
    let partial = |text| OrderRow {
        answers_key: false,
        ..row(text, 0)
    };
    let rows = [
        row("乌力吉", 0),
        row("物理及", LATTICE_SOURCE),
        row("误立即及", LATTICE_SOURCE),
        row("物理机", LATTICE_SOURCE),
        row("物理即", LATTICE_SOURCE),
        row("物理急", LATTICE_SOURCE),
        partial("物理"),
        row("屋里及时", LATTICE_SOURCE),
    ];
    assert_eq!(
        runner_up_order_pooled(0, &rows, &[], 32),
        Some(vec![0, 1, 3, 4, 2, 6, 5, 7])
    );
}

/// 只回答按键前缀或补全到按键之后的生成行不是整串的读法，字数不同时留在原位。
#[test]
fn other_widths_need_a_whole_key_reading() {
    let completion = OrderRow {
        answers_key: false,
        ..row("问及按们", LATTICE_SOURCE)
    };
    let rows = [row("问间", LATTICE_SOURCE), completion, row("文件", 0)];
    assert_eq!(runner_up_order_pooled(0, &rows, &[], 32), None);
}

/// 引擎放在第一条读法正后方的全拼纠错整句留在第二位，占掉一条留下的读法名额；放在整句块之后的、双拼的照旧。
#[test]
fn a_quanpin_correction_seated_after_the_first_reading_keeps_its_seat() {
    let quanpin = SchemeType::Quanpin as u8;
    let shuangpin = SchemeType::Shuangpin as u8;
    let corrected = |text| OrderRow {
        corrected: true,
        ..row(text, LATTICE_SOURCE)
    };
    let order = |scheme, rows: &[OrderRow<'_>], seats: &[usize]| {
        let pinned = engine_seated_correction(scheme, rows, seats);
        runner_up_order_pinned(scheme, rows, &[], 0, pinned)
    };
    let identity = |count: usize| (0..count).collect::<Vec<_>>();
    let seated = [
        row("仙子啊我大哟段话", LATTICE_SOURCE),
        corrected("现在我打一段话"),
        row("仙子啊我打哟段话", LATTICE_SOURCE),
        row("仙子啊我打哟端华", LATTICE_SOURCE),
        row("仙子啊我大哟端华", LATTICE_SOURCE),
        row("仙子", 0),
        row("仙", 0),
    ];
    assert_eq!(
        engine_seated_correction(quanpin, &seated, &identity(7)),
        Some(1)
    );
    assert_eq!(
        order(quanpin, &seated, &identity(7)),
        Some(vec![0, 1, 2, 5, 6, 3, 4])
    );
    // 不给座位时照旧按读法降位。
    assert_eq!(
        runner_up_order(quanpin, &seated),
        Some(vec![0, 2, 3, 1, 5, 6, 4])
    );
    // 重排器把引擎的第三条读法提到首位后，纠错句被挤到第三格；按引擎座位仍认得出它，回到第二位。
    let rotated = [
        row("仙子啊我打哟段话", LATTICE_SOURCE),
        row("仙子啊我大哟段话", LATTICE_SOURCE),
        corrected("现在我打一段话"),
        row("仙子啊我打哟端华", LATTICE_SOURCE),
        row("仙子", 0),
    ];
    let rotated_seats = [2, 0, 1, 3, 4];
    assert_eq!(
        engine_seated_correction(quanpin, &rotated, &rotated_seats),
        Some(2)
    );
    assert_eq!(
        order(quanpin, &rotated, &rotated_seats),
        Some(vec![0, 2, 1, 4, 3])
    );
    // 坐首位的纠错句留在首位，读法按第一条字面读法的字数认：按纠错句的字数认，七字句后面的八字字面读法一条也不会降位。
    let leading = [
        corrected("现在我打一段话"),
        row("仙子啊我打哟段话", LATTICE_SOURCE),
        row("仙子啊我大哟段话", LATTICE_SOURCE),
        row("仙子啊我打哟端华", LATTICE_SOURCE),
        row("仙子啊我大哟端华", LATTICE_SOURCE),
        row("仙子", 0),
    ];
    assert_eq!(
        engine_seated_correction(quanpin, &leading, &identity(6)),
        Some(0)
    );
    assert_eq!(
        order(quanpin, &leading, &identity(6)),
        Some(vec![0, 1, 2, 5, 3, 4])
    );
    // 字数和读法相同也一样：它不按读法占座，也就不会因为超出名额挪到表尾。
    let same_width = [
        row("仙子啊我大哟段话", LATTICE_SOURCE),
        corrected("现在啊我打一段话"),
        row("仙子啊我打哟段话", LATTICE_SOURCE),
        row("仙子啊我打哟端华", LATTICE_SOURCE),
        row("仙子", 0),
    ];
    assert_eq!(
        order(quanpin, &same_width, &identity(5)),
        Some(vec![0, 1, 2, 4, 3])
    );
    // 双拼的纠错句不由这里保座。
    assert_eq!(
        engine_seated_correction(shuangpin, &seated, &identity(7)),
        None
    );
    // 引擎排在整句块之后的纠错句照旧：留下三条读法，它跟在后面。
    let behind = [
        row("仙子啊我大哟段话", LATTICE_SOURCE),
        row("仙子啊我打哟段话", LATTICE_SOURCE),
        row("仙子啊我打哟端华", LATTICE_SOURCE),
        row("仙子啊我大哟端华", LATTICE_SOURCE),
        corrected("现在我打一段话"),
        row("仙子", 0),
    ];
    assert_eq!(
        engine_seated_correction(quanpin, &behind, &identity(6)),
        None
    );
    assert_eq!(
        order(quanpin, &behind, &identity(6)),
        Some(vec![0, 1, 2, 4, 5, 3])
    );
    // 两字读法本来只留一条；纠错句保座后也不会把其余读法全留下。
    let short = [
        row("你好", LATTICE_SOURCE),
        corrected("您好"),
        row("倪好", LATTICE_SOURCE),
        row("你", 0),
    ];
    assert_eq!(order(quanpin, &short, &identity(4)), Some(vec![0, 1, 3, 2]));
    // 座位长度对不上时不保座。
    assert_eq!(engine_seated_correction(quanpin, &short, &[0, 1]), None);
}

/// 带触点查出的双拼表里，落点支持的纠错整句不算整句读法：前三条字面读法照旧留在前面、其余挪到表尾，纠错行留在引擎给的座位上。没有触点时它和别的读法一样被挪走。
#[test]
fn touch_priced_corrections_keep_their_engine_seat() {
    let shuangpin = SchemeType::Shuangpin as u8;
    let corrected = OrderRow {
        corrected: true,
        ..row("没关系", LATTICE_SOURCE)
    };
    let rows = [
        row("没跟系", LATTICE_SOURCE),
        row("美跟系", LATTICE_SOURCE),
        row("没根系", LATTICE_SOURCE),
        row("美根系", LATTICE_SOURCE),
        corrected,
        row("没跟", 0),
        row("没", 0),
    ];
    let supported = [false, false, false, false, true, false, false];
    assert_eq!(
        runner_up_order_with(shuangpin, &rows, &supported),
        Some(vec![0, 1, 2, 4, 5, 6, 3])
    );
    assert_eq!(
        runner_up_order_with(shuangpin, &rows, &[]),
        Some(vec![0, 1, 2, 5, 6, 3, 4])
    );
    assert_eq!(
        runner_up_order_with(shuangpin, &rows, &[]),
        runner_up_order(shuangpin, &rows)
    );
    // 长度对不上的列整列作废，不会错把别的行当成落点支持的。
    assert_eq!(
        runner_up_order_with(shuangpin, &rows, &supported[..6]),
        runner_up_order(shuangpin, &rows)
    );
    // 只有纠错行才看这一列：字面读法即使被标上也照旧算读法。
    let mut literal = supported;
    literal[3] = true;
    assert_eq!(
        runner_up_order_with(shuangpin, &rows, &literal),
        Some(vec![0, 1, 2, 4, 5, 6, 3])
    );
    // 纠错行挤在前三条读法里时，没有触点它占掉一个名额；有触点时让出名额，第三条字面读法坐到前两条后面，纠错行跟在它后面。
    let crowded = [
        row("没跟系", LATTICE_SOURCE),
        row("美跟系", LATTICE_SOURCE),
        corrected,
        row("没根系", LATTICE_SOURCE),
        row("没", 0),
    ];
    assert_eq!(
        runner_up_order_with(shuangpin, &crowded, &[]),
        Some(vec![0, 1, 2, 4, 3])
    );
    assert_eq!(
        runner_up_order_with(shuangpin, &crowded, &[false, false, true, false, false]),
        Some(vec![0, 1, 3, 2, 4])
    );
}

/// 守卫的另一半（#10018 PR3）：引擎按首选规则把双拼纠错整句放在第一位时（它同时是落点支持的那一行），重排器不跑模型、不把它换下去，次选读法的后移也不动它，字面整句留在第二位、前三条字面读法照旧在它后面。全拼同样不交给模型：字面整句读法在场时，纠错句坐首位是引擎按 `typo_lead_margin` 定的（`typo_sentence_beside_literal`）。
#[test]
fn a_shuangpin_correction_the_engine_put_first_stays_first() {
    let shuangpin = SchemeType::Shuangpin as u8;
    let rows = [
        OrderRow {
            corrected: true,
            ..row("没关系", LATTICE_SOURCE)
        },
        row("没跟系", LATTICE_SOURCE),
        row("美跟系", LATTICE_SOURCE),
        row("没根系", LATTICE_SOURCE),
        row("美根系", LATTICE_SOURCE),
        row("没跟", 0),
        row("没", 0),
    ];
    assert!(!rerank_needs_model(shuangpin, false, &rows));
    assert!(!rerank_needs_model(SchemeType::Quanpin as u8, false, &rows));
    let supported = [true, false, false, false, false, false, false];
    let order = runner_up_order_with(shuangpin, &rows, &supported).unwrap();
    assert_eq!(order, vec![0, 1, 2, 3, 5, 6, 4]);
    assert_eq!(order.iter().position(|&row| row == 1), Some(1));
}

/// 同一张表里有两条纠错整句（模糊音替代读法按平面表查出的那条没过落点的闸）：只有落点支持的那条留在座位上，另一条照旧沉底。
#[test]
fn only_the_touch_supported_correction_keeps_its_seat() {
    let shuangpin = SchemeType::Shuangpin as u8;
    let corrected = |text: &'static str| OrderRow {
        corrected: true,
        ..row(text, LATTICE_SOURCE)
    };
    let rows = [
        row("没跟系", LATTICE_SOURCE),
        row("美跟系", LATTICE_SOURCE),
        row("没根系", LATTICE_SOURCE),
        row("美根系", LATTICE_SOURCE),
        corrected("没关系"),
        corrected("美关系"),
        row("没跟", 0),
        row("没", 0),
    ];
    let supported = [false, false, false, false, true, false, false, false];
    assert_eq!(
        runner_up_order_with(shuangpin, &rows, &supported),
        Some(vec![0, 1, 2, 4, 6, 7, 3, 5])
    );
}

#[test]
fn runner_up_order_leaves_lists_it_has_no_say_over() {
    let korean = SchemeType::Korean as u8;
    let rows = [
        row("你好", LATTICE_SOURCE),
        row("倪好", LATTICE_SOURCE),
        row("你", 0),
    ];
    assert_eq!(runner_up_order(korean, &rows), None);
    // 少于两行、没有整句读法、整句只有一个字（假名）、或排列不变时都返回 None。
    assert_eq!(runner_up_order(0, &rows[..1]), None);
    assert_eq!(runner_up_order(0, &[row("你", 0), row("尼", 0)]), None);
    assert_eq!(
        runner_up_order(0, &[row("あ", LATTICE_SOURCE), row("ア", LATTICE_SOURCE)]),
        None
    );
    assert_eq!(
        runner_up_order(0, &[row("你好", LATTICE_SOURCE), row("你", 0)]),
        None
    );
}

/// 输入读得通时，纠错整句要在混合分上比最好的字面读法高出 `CORRECTION_RERANK_MARGIN` 才被提上来；字面读法之间照常比较。词网格分相同，混合分之差是模型分之差的一半（权重 0.5）。
#[test]
fn a_correction_beside_literal_readings_needs_the_margin_to_lead() {
    let texts = ["我的班不大", "我的版不大", "我的办不到"].map(String::from);
    let sources = [LATTICE_SOURCE; 3];
    let answers = [true; 3];
    let corrected = [false, false, true];
    let evidence = [Some(StaticEvidence {
        log_prob_milli_nats: -5000,
        characters: 5,
    }); 3];
    let rows = ParallelOrderRows::new(&texts, &sources, &answers, &corrected)
        .with_static_evidence(&evidence);
    let quanpin = SchemeType::Quanpin as u8;
    let pick = |means: &[(&'static str, f32)]| {
        let mut scorer = Means {
            means: means.to_vec(),
            window: 64,
            context: String::new(),
        };
        rerank_pick_within(&mut scorer, "", quanpin, false, &rows, 0)
    };
    let below = 2.0 * CORRECTION_RERANK_MARGIN as f32 - 0.2;
    let above = 2.0 * CORRECTION_RERANK_MARGIN as f32 + 0.2;
    assert_eq!(
        pick(&[
            ("我的班不大", -4.0),
            ("我的版不大", -5.0),
            ("我的办不到", -4.0 + below)
        ]),
        None
    );
    assert_eq!(
        pick(&[
            ("我的班不大", -4.0),
            ("我的版不大", -3.5),
            ("我的办不到", -4.0 + below)
        ]),
        Some(1)
    );
    assert_eq!(
        pick(&[
            ("我的班不大", -4.0),
            ("我的版不大", -5.0),
            ("我的办不到", -4.0 + above)
        ]),
        Some(2)
    );
}

/// 逐字平均分照表给，表外 -5；记下读到的上文。
struct Means {
    means: Vec<(&'static str, f32)>,
    window: usize,
    context: String,
}

impl CandidateScorer for Means {
    fn context_length(&self) -> usize {
        self.window
    }

    fn log_probabilities(&mut self, context: &str, candidates: &[&str]) -> Vec<f32> {
        self.context = context.to_owned();
        candidates
            .iter()
            .map(|text| {
                self.means
                    .iter()
                    .find(|(row, _)| row == text)
                    .map_or(-5.0, |(_, mean)| *mean)
            })
            .collect()
    }
}

fn means(means: &[(&'static str, f32)], window: usize) -> Means {
    Means {
        means: means.to_vec(),
        window,
        context: String::new(),
    }
}

#[test]
fn prediction_order_ranks_by_total_and_keeps_weight_order_on_ties() {
    // 们都 平均 -1 总分 -2，们 平均 -1.5 总分 -1.5；乙 丙 同分，保持原来的先后。NaN 排到最后。
    let mut scorer = means(&[("们都", -1.0), ("们", -1.5), ("怪", f32::NAN)], 64);
    let order = prediction_order(&mut scorer, "我", &["怪", "乙", "们都", "丙", "们"]).unwrap();
    assert_eq!(order, [4, 2, 1, 3, 0]);
    assert_eq!(scorer.context, "我");
}

#[test]
fn prediction_order_declines_one_row_and_a_wrong_length() {
    let mut scorer = means(&[], 64);
    assert_eq!(prediction_order(&mut scorer, "", &["们"]), None);
    struct Short;
    impl CandidateScorer for Short {
        fn context_length(&self) -> usize {
            64
        }
        fn log_probabilities(&mut self, _: &str, _: &[&str]) -> Vec<f32> {
            Vec::new()
        }
    }
    assert_eq!(prediction_order(&mut Short, "", &["们", "的"]), None);
}

#[test]
fn prediction_order_trims_the_context_like_the_keystroke_rerank() {
    let context = "今天天气很好我们一起去公园散步".repeat(8);
    let mut scorer = means(&[], 64);
    prediction_order(&mut scorer, &context, &["们", "一起"]).unwrap();
    assert_eq!(scorer.context, rerank_context(&context, 64, 2));
    assert!(scorer.context.chars().count() < context.chars().count());
}
