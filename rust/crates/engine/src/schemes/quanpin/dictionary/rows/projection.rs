//! Projection, cache keys and fuzzy-row ordering for dictionary results.

use super::*;

/// 模糊行默认留在字面候选之后；用户调频过的模糊行要和同覆盖的字典行按新权重比较，否则它永远跨不过字面候选组（#11321）。只在日志确认这条权重由用户写入时启用，保留未学习模糊候选的原有站位。
pub(super) fn promote_learned_fuzzy_rows(rows: &mut [WordItem], user_db: &std::path::Path) {
    let learned = rows.iter().any(|row| {
        row.fuzzy
            && row.source.is_dictionary()
            && has_matching_user_weight(
                user_db,
                PersonalDictionaryKind::Pinyin,
                &row.canonical_pinyin,
                &row.word,
                row.weight,
            )
    });
    if !learned {
        return;
    }
    let mut start = 0;
    while start < rows.len() {
        let coverage = rows[start]
            .pinyin
            .bytes()
            .filter(|&byte| byte != b'\'')
            .count();
        let end = start
            + rows[start..]
                .iter()
                .take_while(|row| {
                    row.pinyin.bytes().filter(|&byte| byte != b'\'').count() == coverage
                })
                .count();
        let bucket = &mut rows[start..end];
        let positions: Vec<usize> = bucket
            .iter()
            .enumerate()
            .filter_map(|(index, row)| row.source.is_dictionary().then_some(index))
            .collect();
        let mut dictionary: Vec<WordItem> = positions
            .iter()
            .map(|&index| bucket[index].clone())
            .collect();
        dictionary.sort_by_key(|row| {
            let learned = !row.fuzzy
                || has_matching_user_weight(
                    user_db,
                    PersonalDictionaryKind::Pinyin,
                    &row.canonical_pinyin,
                    &row.word,
                    row.weight,
                );
            std::cmp::Reverse(if learned { row.weight } else { i64::MIN })
        });
        for (index, row) in positions.into_iter().zip(dictionary) {
            bucket[index] = row;
        }
        start = end;
    }
}

/// 按缓存字段拆分借用，使调用方能同时读取系列槽配置；完整键核对和冷副本规则集中保留。
#[cfg(test)]
pub(super) fn project_cached_resolution<T>(
    cache: &mut FifoCache<u64, CachedResolution>,
    raw: &str,
    segmentation: &str,
    segments: &[String],
    types: u32,
    project: impl FnOnce(Cow<'_, SeriesResolution>) -> T,
) -> (u64, T) {
    project_cached_resolution_with(
        cache,
        raw,
        segmentation,
        types,
        || resolve_series_query(raw, segments, types),
        project,
    )
}

/// 解析热命中不调用构造闭包；常规查询因此可把音节拥有值延迟到真正未命中时。
pub(super) fn project_cached_resolution_with<T>(
    cache: &mut FifoCache<u64, CachedResolution>,
    raw: &str,
    segmentation: &str,
    types: u32,
    resolve: impl FnOnce() -> SeriesResolution,
    project: impl FnOnce(Cow<'_, SeriesResolution>) -> T,
) -> (u64, T) {
    let hash = resolution_cache_hash(types, raw, segmentation);
    if let Some(cached) = cache.get_ref(&hash) {
        if resolution_cache_key_matches(&cached.key, types, raw, segmentation) {
            return (hash, project(Cow::Borrowed(&cached.resolution)));
        }
    }
    let resolution = resolve();
    let key = format!("{types}\u{1f}{raw}\u{1f}{segmentation}");
    cache.insert(
        hash,
        CachedResolution {
            key,
            resolution: resolution.clone(),
        },
    );
    (hash, project(Cow::Owned(resolution)))
}

/// 直接构造拥有型候选；缓存行可用惰性克隆迭代，避免完整的中间行页。
pub(super) fn matched_items(
    rows: impl IntoIterator<Item = DictRow>,
    matched_code: &str,
) -> Vec<WordItem> {
    rows.into_iter()
        .map(|row| {
            WordItem::new(
                matched_code,
                row.value,
                row.weight,
                CandidateSource::Database,
                row.key,
            )
        })
        .collect()
}

/// `tbl_1_<c>` 的行转成 `WordItem(key, value, weight, Database, key)`。
pub(super) fn initial_items(rows: Vec<DictRow>) -> Vec<WordItem> {
    rows.into_iter()
        .map(|row| {
            WordItem::new(
                row.key.clone(),
                row.value,
                row.weight,
                CandidateSource::Database,
                row.key,
            )
        })
        .collect()
}

/// `query_lattice_span` 经过跨度缓存；哈希碰撞时重新查库，不混用不同跨度或上限的结果。
/// 跨度来自已切分的音节，每项不含撇号，因此分隔符编码能核对原样音节边界。
pub(super) fn cached_lattice_span(
    database: &PinyinDatabase,
    cache: &mut FifoCache<u64, CachedLatticeSpan>,
    span: &[String],
    span_limit: usize,
) -> Vec<DictRow> {
    let hash = lattice_span_cache_hash(span_limit, span);
    if let Some(cached) = cache.get_ref(&hash) {
        if lattice_span_cache_key_matches(cached, span_limit, span) {
            return cached.rows.clone();
        }
    }
    let rows = if has_only_complete_pinyin_segments(span) {
        database.query_lattice_span(span, span_limit)
    } else {
        database.query_lattice_span_with_incomplete_segments(span, span_limit)
    };
    let mut key = String::with_capacity(span.iter().map(|syllable| syllable.len() + 1).sum());
    for syllable in span {
        key.push('\'');
        key.push_str(syllable);
    }
    cache.insert(
        hash,
        CachedLatticeSpan {
            span_limit,
            span: key,
            rows: rows.clone(),
        },
    );
    rows
}

pub(super) fn ensure_cached_lattice_span(
    database: &PinyinDatabase,
    cache: &mut FifoCache<u64, CachedLatticeSpan>,
    span: &[String],
    span_limit: usize,
) {
    let hash = lattice_span_cache_hash(span_limit, span);
    if let Some(cached) = cache.get_ref(&hash) {
        if lattice_span_cache_key_matches(cached, span_limit, span) {
            // 预热批次可能命中上一轮缓存；把命中项移到队尾，避免后续冷跨度插入时把本轮早先命中的项驱逐，导致借用查询找不到刚预热的行。
            let cached = cache
                .remove(&hash)
                .expect("lattice span cache hit disappeared");
            cache.insert(hash, cached);
            return;
        }
    }
    let rows = if has_only_complete_pinyin_segments(span) {
        database.query_lattice_span(span, span_limit)
    } else {
        database.query_lattice_span_with_incomplete_segments(span, span_limit)
    };
    let mut key = String::with_capacity(span.iter().map(|syllable| syllable.len() + 1).sum());
    for syllable in span {
        key.push('\'');
        key.push_str(syllable);
    }
    cache.insert(
        hash,
        CachedLatticeSpan {
            span_limit,
            span: key,
            rows,
        },
    );
}

pub(super) fn cached_lattice_span_ref<'a>(
    cache: &'a FifoCache<u64, CachedLatticeSpan>,
    span: &[String],
    span_limit: usize,
) -> Option<&'a [DictRow]> {
    let hash = lattice_span_cache_hash(span_limit, span);
    let cached = cache.get_ref(&hash)?;
    lattice_span_cache_key_matches(cached, span_limit, span).then_some(cached.rows.as_slice())
}

pub(super) fn warm_lattice_span_cache(
    database: &PinyinDatabase,
    cache: &mut FifoCache<u64, CachedLatticeSpan>,
    syllables: &[String],
    span_limit: usize,
    max_phrase_syllables: usize,
) {
    let max_len = max_phrase_syllables.max(1);
    for start in 0..syllables.len() {
        for end in start + 1..=syllables.len().min(start + max_len) {
            ensure_cached_lattice_span(database, cache, &syllables[start..end], span_limit);
        }
    }
}

/// `sentence_decode_cache` 的键：音节串、这次查询的纠错类型、是否规划纠错整句、是不是一句话的开头，以及挂着整句打分器时的上文。纠错整句只在纠错类型和规划允许时才解，句首的语气词要扣分（`LatticeOptions::opens_sentence`），同一串音节在这些情况下的结果不同。
pub(super) fn sentence_decode_key(
    segments: &[String],
    types: u32,
    typo_eligible: bool,
    opens_sentence: bool,
    model_context: Option<&str>,
) -> String {
    let mut key = String::with_capacity(
        segments
            .iter()
            .map(|segment| segment.len() + 1)
            .sum::<usize>()
            + 12,
    );
    for (index, segment) in segments.iter().enumerate() {
        if index > 0 {
            key.push('\'');
        }
        key.push_str(segment);
    }
    key.push('\u{1f}');
    key.push_str(&types.to_string());
    key.push(if typo_eligible { 't' } else { '-' });
    key.push(if opens_sentence { 's' } else { '-' });
    // 挂着整句打分器时，解出来的整句随上文而变。
    if let Some(context) = model_context {
        key.push('\u{1f}');
        key.push_str(context);
    }
    key
}

pub(super) fn lattice_span_count(syllable_count: usize, max_phrase_syllables: usize) -> usize {
    let max_len = max_phrase_syllables.max(1);
    (0..syllable_count)
        .map(|start| syllable_count.min(start.saturating_add(max_len)) - start)
        .sum()
}

pub(super) fn lattice_span_cache_hash(span_limit: usize, span: &[String]) -> u64 {
    let mut hasher = DefaultHasher::new();
    span_limit.hash(&mut hasher);
    span.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn lattice_span_cache_key_matches(
    cached: &CachedLatticeSpan,
    span_limit: usize,
    span: &[String],
) -> bool {
    if cached.span_limit != span_limit {
        return false;
    }
    let mut remaining = cached.span.as_str();
    for syllable in span {
        let Some(rest) = remaining.strip_prefix('\'') else {
            return false;
        };
        let Some(rest) = rest.strip_prefix(syllable) else {
            return false;
        };
        remaining = rest;
    }
    remaining.is_empty()
}

// 只有参数字节恰好等于音节拼接结果才借用，保留空段、别名及嵌入撇号的旧键。
pub(super) fn series_prefix_key<'a>(segmentation: &'a str, segments: &[String]) -> Cow<'a, str> {
    let mut remaining = segmentation;
    for (index, segment) in segments.iter().enumerate() {
        if index != 0 {
            let Some(rest) = remaining.strip_prefix('\'') else {
                return Cow::Owned(join_segments(segments));
            };
            remaining = rest;
        }
        let Some(rest) = remaining.strip_prefix(segment.as_str()) else {
            return Cow::Owned(join_segments(segments));
        };
        remaining = rest;
    }
    if remaining.is_empty() {
        Cow::Borrowed(segmentation)
    } else {
        Cow::Owned(join_segments(segments))
    }
}

#[cfg(test)]
pub(super) fn truncate_last_segment(segmentation: &mut String) {
    if let Some(boundary) = segmentation.rfind('\'') {
        segmentation.truncate(boundary);
    } else {
        segmentation.clear();
    }
}

pub(super) fn series_slot_key(
    cache_key: &str,
    options: &SentenceAssociationOptions,
    has_rerankers: bool,
    rescoring_context: &str,
) -> String {
    let context_suffix = if has_rerankers {
        rescoring_context.len() + 1
    } else {
        0
    };
    let mut slot = String::with_capacity(cache_key.len() + 5 + context_suffix);
    slot.push_str(cache_key);
    slot.push('\u{1f}');
    slot.push('S');
    slot.push(if options.word_lattice { '1' } else { '0' });
    slot.push(if options.neural_keyboard { '1' } else { '0' });
    slot.push(if options.show_next_on_duplicate {
        '1'
    } else {
        '0'
    });
    if has_rerankers {
        slot.push('\u{1f}');
        slot.push_str(rescoring_context);
    }
    slot
}

pub(super) fn fuzzy_segmentation<'a>(
    segmentation: &'a str,
    normalized_segments: &[String],
) -> Cow<'a, str> {
    if segmentation.is_empty() {
        Cow::Owned(join_segments(normalized_segments))
    } else {
        Cow::Borrowed(segmentation)
    }
}

pub(super) fn fuzzy_cache_hash(rules: u32, segmentation: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    rules.hash(&mut hasher);
    segmentation.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn fuzzy_cache_key_matches(
    cached: &CachedFuzzyCandidates,
    rules: u32,
    segmentation: &str,
) -> bool {
    cached.rules == rules && cached.segmentation == segmentation
}

/// 行缓存命中时把热页直接投影进结果，返回那一项记下的路径条数；没命中时什么也不做，把读音原样交回，给 [`append_queried_fuzzy_rows`] 去查。
pub(super) fn append_cached_fuzzy_rows<'a>(
    cache: &mut FifoCache<u64, CachedFuzzyRows>,
    rules: u32,
    limit: usize,
    typed: impl Into<Cow<'a, str>>,
    result: &mut Vec<WordItem>,
) -> std::result::Result<usize, Cow<'a, str>> {
    let typed = typed.into();
    let hash = fuzzy_row_cache_hash(rules, limit, &typed);
    match cache.get_ref(&hash) {
        Some(cached) if fuzzy_row_cache_key_matches(cached, rules, limit, &typed) => {
            append_fuzzy_items(&cached.rows, &cached.typed, result);
            Ok(cached.path_count)
        }
        _ => Err(typed),
    }
}

/// 行缓存没命中：按展开好的路径查库，整页连同这段读音存进行缓存，再像命中时一样投影进结果，候选与缓存页共用文字字段。
pub(super) fn append_queried_fuzzy_rows<'a>(
    database: &PinyinDatabase,
    cache: &mut FifoCache<u64, CachedFuzzyRows>,
    paths: &[Vec<String>],
    rules: u32,
    limit: usize,
    typed: impl Into<Cow<'a, str>>,
    result: &mut Vec<WordItem>,
) {
    // 按长度复制一份：缓存页一直留着它，调用方交来的缓冲区可能带着多余的容量。
    let typed = SharedString::from(typed.into().as_ref());
    let hash = fuzzy_row_cache_hash(rules, limit, &typed);
    let page = database.query_exact_segmentations_keyed_flat(paths, FUZZY_ROW_LIMIT);
    // 按行数申请：原地收集会沿用 SQLite 页按上限预留的整块缓冲区，缓存页就一直占着它。
    let mut rows = Vec::with_capacity(page.len());
    rows.extend(page.into_iter().map(FuzzyRow::from));
    append_fuzzy_items(&rows, &typed, result);
    cache.insert(
        hash,
        CachedFuzzyRows {
            rules,
            limit,
            typed,
            path_count: paths.len(),
            rows,
        },
    );
}

/// 把一页模糊行投影成候选：读音、完整拼音和词面都只加引用计数。
pub(super) fn append_fuzzy_items(
    rows: &[FuzzyRow],
    typed: &SharedString,
    result: &mut Vec<WordItem>,
) {
    result.reserve(rows.len());
    result.extend(rows.iter().map(|row| WordItem {
        pinyin: typed.clone(),
        canonical_pinyin: row.key.clone(),
        word: row.value.clone(),
        weight: row.weight,
        source: CandidateSource::Database,
        fuzzy: true,
        ..WordItem::default()
    }));
}

/// 行缓存键里的上限。同一组音节展开出的路径只取决于 `limit` 与读法组合数 `combinations` 中较小的那个（见 [`fuzzy_segmentations`]），所以不受上限截断（`combinations <= limit`）时一律记作 `FUZZY_SEGMENTATION_LIMIT`：九键一键的二三十条切分各自剩下的预算不同，同一段读音前缀原来会因为上限不同而反复查库（#10457）。受截断时保留实际上限。键里的数总是「用它展开会得到同样的路径」，所以命中项与重新查库完全相同。
pub(super) fn fuzzy_row_key_limit(combinations: usize, limit: usize) -> usize {
    if combinations <= limit {
        FUZZY_SEGMENTATION_LIMIT
    } else {
        limit
    }
}

pub(super) fn fuzzy_row_cache_hash(rules: u32, limit: usize, typed: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    rules.hash(&mut hasher);
    limit.hash(&mut hasher);
    typed.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn fuzzy_row_cache_key_matches(
    cached: &CachedFuzzyRows,
    rules: u32,
    limit: usize,
    typed: &str,
) -> bool {
    cached.rules == rules && cached.limit == limit && cached.typed == typed
}

pub(super) fn path_cache_key<'a>(raw: &'a str, segmentation: &'a str) -> &'a str {
    if segmentation.is_empty() {
        raw
    } else {
        segmentation
    }
}

/// 自动切分的冷副本先写入备忘，别名规范化只修改返回值，保留原有缓存容量与内容。
pub(super) fn resolve_cached_segments(
    cache: &mut FifoCache<String, Vec<String>>,
    raw: &str,
    segmentation: &str,
) -> Vec<String> {
    let mut segments = if segmentation.is_empty() {
        if let Some(cached) = lookup_cached_segments(cache, raw) {
            cached
        } else {
            let segments = first_correction_cut(raw).unwrap_or_default();
            cache.insert(raw.to_owned(), segments.clone());
            segments
        }
    } else {
        split_segments(segmentation)
    };
    normalize_umlaut_aliases(&mut segments);
    segments
}

pub(super) fn lookup_cached_segments(
    cache: &FifoCache<String, Vec<String>>,
    key: &str,
) -> Option<Vec<String>> {
    cache.get_ref_by(key).cloned()
}

pub(super) fn resolution_cache_hash(types: u32, raw: &str, segmentation: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    types.hash(&mut hasher);
    raw.hash(&mut hasher);
    segmentation.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn resolution_cache_key_matches(
    key: &str,
    types: u32,
    raw: &str,
    segmentation: &str,
) -> bool {
    let mut parts = key.split('\u{1f}');
    parts.next().and_then(|part| part.parse().ok()) == Some(types)
        && parts.next() == Some(raw)
        && parts.next() == Some(segmentation)
        && parts.next().is_none()
}

/// The readings that compete with the primary one (QD:394-443): with a mask, the same-cost corrections and then every correction-mode cut; for a short all-complete input, every complete segmentation of the letters. Deduplicated against the primary and the costlier cuts, at most 32.
pub(super) fn alternative_segmentations(
    raw: &str,
    segments: &[String],
    resolution: &SeriesResolution,
    types: u32,
) -> Vec<Vec<String>> {
    let mut alternatives = Vec::new();
    // Seeding the costlier cuts keeps them out of the frequency-competing tier; they are appended after it.
    let mut seen: [Option<String>; ALTERNATIVE_SEGMENTATION_SEEN_CAPACITY] =
        std::array::from_fn(|_| None);
    let mut seen_length = 0;
    let primary_segmentation = resolution.segmentation.as_str();
    for cut in &resolution.costlier_corrected_cuts {
        remember_segmentation_key(
            &mut seen,
            &mut seen_length,
            primary_segmentation,
            join_segments(cut),
        );
    }
    let mut append = |candidate: Vec<String>| {
        let key = join_segments(&candidate);
        if !key.is_empty()
            && alternatives.len() < SYLLABLE_GRAPH_PATH_LIMIT
            && remember_segmentation_key(&mut seen, &mut seen_length, primary_segmentation, key)
        {
            if alternatives.is_empty() {
                alternatives.reserve(SYLLABLE_GRAPH_PATH_LIMIT);
            }
            alternatives.push(candidate);
        }
    };
    // Correction-mode alternatives follow the autocorrect switch; offering them unconditionally made a misspelled "sahng" produce the corrected word with autocorrection turned off. Correction alternatives go first: they explain the letters actually typed, which the alias readings after them do not.
    if types != 0 {
        for cut in &resolution.alternative_corrected_cuts {
            append(cut.to_vec());
        }
        for cut in cut_pinyin_by_mode(raw, CutMode::Correction) {
            append(cut);
        }
    }
    if !raw.contains('\'')
        && segments.len() <= MAX_SYLLABLES_FOR_MULTIPLE_SEGMENTATIONS
        && has_only_complete_pinyin_segments(segments)
    {
        let graph = build_syllable_graph(raw);
        for path in enumerate_complete_segmentations(&graph, SYLLABLE_GRAPH_PATH_LIMIT) {
            append(path);
        }
    }
    alternatives
}

pub(super) fn remember_segmentation_key(
    seen: &mut [Option<String>; ALTERNATIVE_SEGMENTATION_SEEN_CAPACITY],
    seen_length: &mut usize,
    primary: &str,
    key: String,
) -> bool {
    if key == primary
        || *seen_length == ALTERNATIVE_SEGMENTATION_SEEN_CAPACITY
        || seen[..*seen_length]
            .iter()
            .flatten()
            .any(|existing| existing == &key)
    {
        return false;
    }
    seen[*seen_length] = Some(key);
    *seen_length += 1;
    true
}

/// 仅接受没有手动边界、没有替换字母的完整切分。
pub(super) fn is_literal_segmentation(raw: &str, segments: &[String]) -> bool {
    !raw.contains('\'')
        && has_only_complete_pinyin_segments(segments)
        && segments
            .iter()
            .flat_map(|segment| segment.bytes())
            .eq(raw.bytes())
}

/// Letters of a row's matched code, what the fuzzy merge sorts by.
pub(super) fn matched_letters(pinyin: &str) -> usize {
    pinyin.bytes().filter(|&byte| byte != b'\'').count()
}

/// 整句只按原拼音解码，`whole_sentence_insert_position` 把它放在原拼音覆盖整个输入的词库行之后；它排到首位，通常是因为原拼音没有这样的词，这时它只是替补。开了模糊音，按模糊读法覆盖整个输入的词库行就是这个输入的整词，替补要让给它：`zongguo` 开 z=zh 时「中国」排到整句「总国」前面。同一档里只要还有原拼音覆盖整个输入的精确词库行（整词、另一种切分的整词，哪怕排在更长的补全词后面），就一行也不动，精确仍先于模糊；补全出的更长词条不算覆盖。挪动只在覆盖整个输入的那一档里做，模糊行之间、其余行之间的先后都不变。不开模糊音时不经过这里。
pub(super) fn yield_stand_in_sentence_to_fuzzy_rows(result: &mut [WordItem]) {
    let Some(first) = result.first() else {
        return;
    };
    if !first.sentence_association {
        return;
    }
    let letters = matched_letters(&first.pinyin);
    let bucket = result
        .iter()
        .take_while(|item| matched_letters(&item.pinyin) == letters)
        .count();
    let typed_reading_answers = result[..bucket].iter().any(|item| {
        !item.fuzzy
            && item.source.is_dictionary()
            && matched_letters(&item.canonical_pinyin) == letters
    });
    if typed_reading_answers {
        return;
    }
    // 稳定排序：模糊行整体挪到前面，各自内部的先后不变。
    result[..bucket].sort_by_key(|item| !item.fuzzy);
}

pub(super) fn first_correction_cut(pinyin: &str) -> Option<Vec<String>> {
    cut_pinyin_by_mode(pinyin, CutMode::Correction)
        .into_iter()
        .next()
}
