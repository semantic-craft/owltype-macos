#!/usr/bin/env python3
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import html
import json
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
from typing import Any

REPO_ROOT = Path(__file__).resolve().parents[1]
PERF_WORK_DIR = REPO_ROOT / "build" / "perf-work"
SCHEMA_VERSION = 1
FRAME_BUDGET_MS = 8.33
SLICE_MIN_SPEEDUP = 1.2

METRIC_KEYS: tuple[str, ...] = (
    "cold_stage_open_ms",
    "warm_gen_open_ms",
    "short_cold_p50_ms",
    "short_cold_p95_ms",
    "short_cold_p99_ms",
    "long_cold_p50_ms",
    "long_cold_p95_ms",
    "long_cold_p99_ms",
    "kb_model_cold_p50_ms",
    "kb_model_cold_p95_ms",
    "kb_model_warm_p95_ms",
    "kb_model_warm_p99_ms",
    "settled_model_p50_ms",
    "settled_model_p95_ms",
    "host_tax_ms",
)

METRIC_LABELS: dict[str, str] = {
    "cold_stage_open_ms": "冷建新代 · 首开",
    "warm_gen_open_ms": "热开旧代 · 重开",
    "short_cold_p50_ms": "短词冷态 p50",
    "short_cold_p95_ms": "短词冷态 p95",
    "short_cold_p99_ms": "短词冷态 p99",
    "long_cold_p50_ms": "长句冷态 p50",
    "long_cold_p95_ms": "长句冷态 p95",
    "long_cold_p99_ms": "长句冷态 p99",
    "kb_model_cold_p50_ms": "键盘模型冷态 p50",
    "kb_model_cold_p95_ms": "键盘模型冷态 p95",
    "kb_model_warm_p95_ms": "键盘模型热态 p95",
    "kb_model_warm_p99_ms": "键盘模型热态 p99",
    "settled_model_p50_ms": "停顿重排模型 p50",
    "settled_model_p95_ms": "停顿重排模型 p95",
    "host_tax_ms": "Swift 宿主税 / 键",
}

FRAME_CHART_METRICS: tuple[str, ...] = (
    "kb_model_warm_p95_ms",
    "settled_model_p95_ms",
    "long_cold_p99_ms",
    "short_cold_p99_ms",
)

OPEN_CHART_METRICS: tuple[str, ...] = (
    "cold_stage_open_ms",
    "warm_gen_open_ms",
    "host_tax_ms",
)

CORPUS_SHORT: tuple[str, ...] = (
    "nihaoma",
    "wohenhao",
    "zaoshanghao",
    "wanshanghao",
    "mingtianjian",
    "xiexieni",
    "buyongxie",
    "duibuqi",
    "meiguanxi",
    "wozhidao",
    "woaini",
    "woxiangqu",
    "qubeijing",
    "woxihuan",
    "chifanle",
    "hechashui",
    "kanyikan",
    "tingyiting",
    "xuezhongwen",
    "xiexie",
    "nihao",
    "zaijian",
    "haode",
    "keyi",
    "shide",
)

CORPUS_LONG: tuple[str, ...] = (
    "woxiangzhidaozenmebanengtigao",
    "tadefangjian",
    "jintiantianqizhenhaowomenqugongyuan",
    "zhognguo",
    "womne",
    "rengongzhinengmoxing",
)


def file_sha256(path: Path) -> str:
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


def summarize_runs(runs: list[float]) -> dict[str, Any]:
    if not runs:
        raise ValueError("metric runs must be non-empty")
    clean = [round(float(v), 4) for v in runs]
    return {
        "median": round(float(statistics.median(clean)), 4),
        "min": round(float(min(clean)), 4),
        "max": round(float(max(clean)), 4),
        "runs": clean,
    }


def merge_extra_metrics(metrics: dict[str, Any], extra: dict[str, Any]) -> None:
    if not isinstance(extra, dict):
        raise ValueError("extra-metrics root must be a JSON object")
    for key, value in extra.items():
        if isinstance(value, (int, float)) and not isinstance(value, bool):
            metrics[key] = summarize_runs([float(value)])
        elif isinstance(value, list) and value and all(
            isinstance(x, (int, float)) and not isinstance(x, bool) for x in value
        ):
            metrics[key] = summarize_runs([float(x) for x in value])
        elif isinstance(value, dict) and "median" in value:
            med = float(value["median"])
            runs = value.get("runs")
            if isinstance(runs, list) and runs:
                metrics[key] = summarize_runs([float(x) for x in runs])
            else:
                metrics[key] = {
                    "median": round(med, 4),
                    "min": round(float(value.get("min", med)), 4),
                    "max": round(float(value.get("max", med)), 4),
                    "runs": [round(med, 4)],
                }
        else:
            raise ValueError(f"unsupported extra metric value for {key!r}")


def validate_measurement(doc: dict[str, Any], role: str) -> None:
    if not isinstance(doc, dict):
        raise ValueError(f"{role} measurement must be a JSON object")
    if doc.get("schema_version") != SCHEMA_VERSION:
        raise ValueError(f"{role} unsupported schema_version: {doc.get('schema_version')!r}")
    metrics = doc.get("metrics")
    if not isinstance(metrics, dict) or not metrics:
        raise ValueError(f"{role} measurement has no metrics")
    for name, entry in metrics.items():
        if not isinstance(entry, dict) or "median" not in entry:
            raise ValueError(f"{role} metric {name!r} missing 'median'")


def evaluate_verdict(
    baseline: dict[str, Any],
    candidate: dict[str, Any],
    target_metrics: list[str] | tuple[str, ...] = (),
    min_speedup: float = 1.2,
    parity_ok: bool = False,
    learning_ok: bool = False,
    slices: list[dict[str, Any]] | None = None,
) -> dict[str, Any]:
    validate_measurement(baseline, "baseline")
    validate_measurement(candidate, "candidate")

    reasons: list[str] = []
    base_errors = int(baseline.get("errors", 0))
    cand_errors = int(candidate.get("errors", 0))
    if base_errors > 0:
        reasons.append(f"baseline errors={base_errors}")
    if cand_errors > 0:
        reasons.append(f"candidate errors={cand_errors}")
    if not parity_ok:
        reasons.append("parity invariant unverified (--parity-ok required)")
    if not learning_ok:
        reasons.append("learning invariant unverified (--learning-ok required)")

    base_metrics: dict[str, Any] = baseline["metrics"]
    cand_metrics: dict[str, Any] = candidate["metrics"]
    target_set = set(target_metrics)

    ordered_keys: list[str] = list(METRIC_KEYS)
    for key in list(base_metrics.keys()) + list(cand_metrics.keys()):
        if key not in ordered_keys:
            ordered_keys.append(key)

    compared: dict[str, dict[str, Any]] = {}
    regressions: list[str] = []
    target_results: list[dict[str, Any]] = []

    for name in ordered_keys:
        in_base = name in base_metrics
        in_cand = name in cand_metrics
        if not in_base and not in_cand:
            continue
        if not in_base or not in_cand:
            missing_side = "candidate" if in_base else "baseline"
            if name in target_set or in_base:
                reasons.append(f"missing metric {name} in {missing_side}")
            continue

        base_entry = base_metrics[name]
        cand_entry = cand_metrics[name]
        base_med = float(base_entry["median"])
        base_min = float(base_entry.get("min", base_med))
        base_max = float(base_entry.get("max", base_med))
        cand_med = float(cand_entry["median"])
        cand_min = float(cand_entry.get("min", cand_med))
        cand_max = float(cand_entry.get("max", cand_med))

        speedup = base_med / max(cand_med, 1e-6)
        delta_ms = cand_med - base_med
        threshold = max(base_max * 1.15, base_med * 1.25 + 0.08)

        status = "OK"
        if cand_med > threshold:
            status = "REGRESSION"
            regressions.append(name)
            reasons.append(
                f"REGRESSION {name}: {base_med:.3f}ms -> {cand_med:.3f}ms (limit {threshold:.3f}ms)"
            )
        elif name in target_set and speedup < min_speedup:
            status = "TARGET_MISS"
            reasons.append(
                f"target {name} speedup {speedup:.2f}x < {min_speedup:.2f}x"
            )
        elif speedup >= min_speedup:
            status = "IMPROVED"

        compared[name] = {
            "name": name,
            "label": METRIC_LABELS.get(name, name),
            "before_ms": round(base_med, 4),
            "after_ms": round(cand_med, 4),
            "base_min": round(base_min, 4),
            "base_max": round(base_max, 4),
            "cand_min": round(cand_min, 4),
            "cand_max": round(cand_max, 4),
            "speedup": round(speedup, 4),
            "delta_ms": round(delta_ms, 4),
            "regression_threshold": round(threshold, 4),
            "is_target": name in target_set,
            "status": status,
        }

    for name in target_metrics:
        if name not in compared:
            reasons.append(f"missing target metric: {name}")
            target_results.append(
                {
                    "name": name,
                    "speedup": 0.0,
                    "passed": False,
                    "status": "MISSING",
                }
            )
        else:
            row = compared[name]
            ok = row["speedup"] >= min_speedup and row["status"] != "REGRESSION"
            target_results.append(
                {
                    "name": name,
                    "speedup": row["speedup"],
                    "passed": ok,
                    "status": row["status"],
                }
            )

    base_host_src = baseline.get("host_tax_source")
    cand_host_src = candidate.get("host_tax_source")
    if "host_tax_ms" in target_set:
        if cand_host_src == "standalone_ffi_probe":
            reasons.append(
                "host_tax_ms target requires real Swift host measurement (--host-tax-xctest or matched --extra-metrics), not standalone_ffi_probe"
            )
        elif base_host_src and cand_host_src and base_host_src != cand_host_src:
            reasons.append(
                f"host_tax_ms provenance mismatch: baseline={base_host_src} vs candidate={cand_host_src}"
            )

    evaluated_slices: list[dict[str, Any]] = []
    for raw_slice in slices or []:
        s_name = str(raw_slice.get("name", "unnamed"))
        s_metric = str(raw_slice.get("metric", ""))
        before_ms = float(raw_slice["before_ms"])
        after_ms = float(raw_slice["after_ms"])
        lines_added = int(raw_slice.get("lines_added", 0))
        lines_deleted = int(raw_slice.get("lines_deleted", 0))
        speedup = before_ms / max(after_ms, 1e-6)
        verdict_tag = "DROP THIS SLICE" if speedup < SLICE_MIN_SPEEDUP else "KEEP"
        if verdict_tag == "DROP THIS SLICE":
            reasons.append(
                f"DROP THIS SLICE: {s_name} ({speedup:.2f}x < {SLICE_MIN_SPEEDUP:.2f}x)"
            )
        evaluated_slices.append(
            {
                "name": s_name,
                "metric": s_metric,
                "before_ms": round(before_ms, 4),
                "after_ms": round(after_ms, 4),
                "speedup": round(speedup, 4),
                "lines_added": lines_added,
                "lines_deleted": lines_deleted,
                "verdict": verdict_tag,
            }
        )

    passed = len(reasons) == 0
    return {
        "passed": passed,
        "verdict": "PASS" if passed else "REJECT",
        "min_speedup": min_speedup,
        "reasons": reasons,
        "invariants": {
            "pinyin_parity": bool(parity_ok),
            "model_parity": bool(parity_ok),
            "learning": bool(learning_ok),
            "zero_regressions": len(regressions) == 0 and base_errors == 0 and cand_errors == 0,
        },
        "errors": {"baseline": base_errors, "candidate": cand_errors},
        "regressions": regressions,
        "target_results": target_results,
        "metrics": compared,
        "slices": evaluated_slices,
    }


def scale_fraction(value: float, max_val: float) -> tuple[float, bool]:
    clamped = max(0.0, value)
    if max_val <= 30.0:
        cap = max(12.0, max_val * 1.12)
        return min(1.0, clamped / cap), False
    knee = 16.67
    cap = max(32.0, max_val * 1.08)
    if clamped <= knee:
        return 0.45 * (clamped / knee), True
    return min(1.0, 0.45 + 0.55 * ((clamped - knee) / max(cap - knee, 1e-6))), True


def fmt_ms(value: float) -> str:
    if value >= 100.0:
        return f"{value:.1f} ms"
    if 0.0 < value < 0.1:
        return f"{value:.3f} ms"
    return f"{value:.2f} ms"


def fmt_speedup(speedup: float) -> str:
    if speedup >= 100.0:
        return f"{speedup:.0f}×"
    if speedup >= 10.0:
        return f"{speedup:.1f}×"
    return f"{speedup:.2f}×"


def build_replay_keyframes(
    before_cold: float,
    after_cold: float,
    before_key: float,
    after_key: float,
) -> tuple[str, int]:
    cadence_ms = 140.0
    n_keys = 8
    eff_before_cold = min(before_cold, 4000.0)
    eff_after_cold = min(after_cold, 4000.0)
    before_end = eff_before_cold + n_keys * cadence_ms + before_key
    after_end = eff_after_cold + n_keys * cadence_ms + after_key
    cycle = max(2400.0, min(8000.0, max(before_end, after_end) + 950.0))

    def pct(t_ms: float) -> float:
        return max(0.0, min(99.5, (t_ms / cycle) * 100.0))

    def cold_kf(name: str, cold_ms: float) -> str:
        end_p = max(0.4, pct(cold_ms))
        return (
            f"@keyframes {name} {{"
            f"0% {{ width: 0%; opacity: 1; }}"
            f"{end_p:.2f}% {{ width: 100%; opacity: 1; }}"
            f"92% {{ width: 100%; opacity: 1; }}"
            f"96%, 100% {{ width: 0%; opacity: 0.2; }}"
            f"}}"
        )

    def tick_kf(name: str, start_ms: float, dur_ms: float) -> str:
        p0 = pct(start_ms)
        p1 = min(93.0, pct(start_ms + max(dur_ms, 8.0)))
        if p1 <= p0 + 0.05:
            p1 = min(93.5, p0 + 0.15)
        return (
            f"@keyframes {name} {{"
            f"0%, {p0:.2f}% {{ opacity: 0.14; transform: scaleY(0.35); }}"
            f"{p1:.2f}%, 92% {{ opacity: 1; transform: scaleY(1); }}"
            f"97%, 100% {{ opacity: 0.14; transform: scaleY(0.35); }}"
            f"}}"
        )

    rules = [
        cold_kf("coldBefore", eff_before_cold),
        cold_kf("coldAfter", eff_after_cold),
    ]
    for idx in range(n_keys):
        rules.append(
            tick_kf(f"tickB{idx}", eff_before_cold + idx * cadence_ms, before_key)
        )
        rules.append(
            tick_kf(f"tickA{idx}", eff_after_cold + idx * cadence_ms, after_key)
        )
    return "\n".join(rules), int(round(cycle))


def render_html(
    baseline: dict[str, Any],
    candidate: dict[str, Any],
    evaluation: dict[str, Any],
) -> str:
    passed = evaluation["passed"]
    metrics: dict[str, dict[str, Any]] = evaluation["metrics"]
    inv = evaluation["invariants"]
    slices: list[dict[str, Any]] = evaluation["slices"]

    frame_rows = [metrics[k] for k in FRAME_CHART_METRICS if k in metrics]
    open_rows = [metrics[k] for k in OPEN_CHART_METRICS if k in metrics]

    frame_max = max(
        [FRAME_BUDGET_MS]
        + [max(r["before_ms"], r["after_ms"]) for r in frame_rows]
    )
    budget_pos, piecewise = scale_fraction(FRAME_BUDGET_MS, frame_max)
    knee_pos, _ = scale_fraction(16.67, frame_max)
    budget_pct = budget_pos * 100.0
    knee_pct = knee_pos * 100.0

    best_speedup = max((m["speedup"] for m in metrics.values()), default=1.0)
    below_120hz = sum(1 for r in frame_rows if r["after_ms"] <= FRAME_BUDGET_MS)

    headline = (
        f"峰值提速 {fmt_speedup(best_speedup)} · {below_120hz}/{len(frame_rows)} 项进入 120Hz（≤ 8.33 ms）"
        if passed
        else " · ".join(evaluation["reasons"][:2])
    )

    def pill(label: str, ok: bool) -> str:
        cls = "pill ok" if ok else "pill bad"
        icon = "✓" if ok else "✗"
        return f'<span class="{cls}"><span class="ico">{icon}</span>{html.escape(label)}</span>'

    reg_count = len(evaluation["regressions"])
    reg_label = "0 regressions" if reg_count == 0 else f"{reg_count} regressions"
    pills_html = "".join(
        [
            pill("pinyin-parity", inv["pinyin_parity"]),
            pill("model-parity", inv["model_parity"]),
            pill("learning", inv["learning"]),
            pill(reg_label, inv["zero_regressions"]),
        ]
    )

    def render_frame_row(row: dict[str, Any]) -> str:
        b_pct = max(0.8, scale_fraction(row["before_ms"], frame_max)[0] * 100.0)
        a_pct = max(0.8, scale_fraction(row["after_ms"], frame_max)[0] * 100.0)
        is_regr = row["status"] == "REGRESSION"
        after_cls = "bar after regr" if is_regr else "bar after"
        if is_regr:
            badge_cls = "sp-badge bad"
            badge_txt = f"{fmt_speedup(row['speedup'])} REGR"
        elif row["status"] == "TARGET_MISS":
            badge_cls = "sp-badge warn"
            badge_txt = f"{fmt_speedup(row['speedup'])} MISS"
        elif row["speedup"] >= 1.2:
            badge_cls = "sp-badge good"
            badge_txt = fmt_speedup(row["speedup"])
        else:
            badge_cls = "sp-badge flat"
            badge_txt = fmt_speedup(row["speedup"])

        return f"""
        <div class="bar-row">
          <div class="row-meta">
            <div class="row-title">{html.escape(row['label'])}</div>
            <div class="row-key">{html.escape(row['name'])}</div>
          </div>
          <div class="track">
            <div class="bar-area">
              <div class="deadline-line" style="left:{budget_pct:.2f}%"></div>
              {f'<div class="knee-line" style="left:{knee_pct:.2f}%"></div>' if piecewise else ''}
              <div class="bar-slot"><div class="bar before" style="width:{b_pct:.2f}%"></div></div>
              <div class="bar-slot"><div class="{after_cls}" style="width:{a_pct:.2f}%"></div></div>
            </div>
            <div class="val-col">
              <span class="val before-val">{fmt_ms(row['before_ms'])}</span>
              <span class="val {'regr-val' if is_regr else 'after-val'}">{fmt_ms(row['after_ms'])}</span>
            </div>
          </div>
          <div class="sp-col"><span class="{badge_cls}">{badge_txt}</span></div>
        </div>
        """

    frame_rows_html = "".join(render_frame_row(r) for r in frame_rows)

    def render_open_row(row: dict[str, Any]) -> str:
        local_max = max(row["before_ms"], row["after_ms"], 0.1) * 1.15
        b_pct = max(2.0, min(100.0, (row["before_ms"] / local_max) * 100.0))
        a_pct = max(2.0, min(100.0, (row["after_ms"] / local_max) * 100.0))
        is_regr = row["status"] == "REGRESSION"
        badge_cls = "sp-badge bad" if is_regr else ("sp-badge good" if row["speedup"] >= 1.2 else "sp-badge flat")
        return f"""
        <div class="open-item">
          <div class="open-head">
            <div>
              <div class="row-title">{html.escape(row['label'])}</div>
              <div class="row-key">{html.escape(row['name'])}</div>
            </div>
            <span class="{badge_cls}">{fmt_speedup(row['speedup'])}</span>
          </div>
          <div class="track">
            <div class="bar-area">
              <div class="bar-slot"><div class="bar before" style="width:{b_pct:.2f}%"></div></div>
              <div class="bar-slot"><div class="bar {'after regr' if is_regr else 'after'}" style="width:{a_pct:.2f}%"></div></div>
            </div>
            <div class="val-col">
              <span class="val before-val">{fmt_ms(row['before_ms'])}</span>
              <span class="val {'regr-val' if is_regr else 'after-val'}">{fmt_ms(row['after_ms'])}</span>
            </div>
          </div>
        </div>
        """

    open_rows_html = "".join(render_open_row(r) for r in open_rows)

    before_cold = metrics.get("cold_stage_open_ms", {}).get("before_ms", 200.0)
    after_cold = metrics.get("cold_stage_open_ms", {}).get("after_ms", 10.0)
    before_key = metrics.get("kb_model_warm_p95_ms", {}).get(
        "before_ms",
        metrics.get("long_cold_p99_ms", {}).get("before_ms", 18.0),
    )
    after_key = metrics.get("kb_model_warm_p95_ms", {}).get(
        "after_ms",
        metrics.get("long_cold_p99_ms", {}).get("after_ms", 2.0),
    )
    keyframes_css, cycle_ms = build_replay_keyframes(before_cold, after_cold, before_key, after_key)
    before_stutter = before_key > FRAME_BUDGET_MS
    after_stutter = after_key > FRAME_BUDGET_MS

    ticks_before = "".join(
        f'<div class="tick {"stutter" if before_stutter else "smooth"}" '
        f'style="animation: tickB{i} {cycle_ms}ms linear infinite"></div>'
        for i in range(8)
    )
    ticks_after = "".join(
        f'<div class="tick {"stutter" if after_stutter else "smooth"}" '
        f'style="animation: tickA{i} {cycle_ms}ms linear infinite"></div>'
        for i in range(8)
    )

    slices_html = ""
    if slices:
        cards = []
        for s in slices:
            drop = s["verdict"] == "DROP THIS SLICE"
            cls = "slice-card drop" if drop else "slice-card keep"
            tag_cls = "sp-badge bad" if drop else "sp-badge good"
            tag_txt = (
                f"DROP THIS SLICE · {fmt_speedup(s['speedup'])}"
                if drop
                else f"KEEP · {fmt_speedup(s['speedup'])}"
            )
            cards.append(
                f"""
                <div class="{cls}">
                  <div class="slice-top">
                    <span class="slice-name">{html.escape(s['name'])}</span>
                    <span class="{tag_cls}">{tag_txt}</span>
                  </div>
                  <div class="slice-sub">
                    <span class="mono">{html.escape(s['metric'])}</span>
                    <span class="mono">{fmt_ms(s['before_ms'])} → {fmt_ms(s['after_ms'])}</span>
                    <span class="diff-pill">+{s['lines_added']} / -{s['lines_deleted']} 行</span>
                  </div>
                </div>
                """
            )
        slices_html = f"""
        <section class="card">
          <div class="card-head">
            <h2>切片收益归因（Per-Slice Attribution）</h2>
            <span class="hint">单切片提速 &lt; 1.20× 自动标记 DROP THIS SLICE 并拦截合入</span>
          </div>
          <div class="slice-grid">{''.join(cards)}</div>
        </section>
        """

    audit_rows = []
    for row in metrics.values():
        st_cls = {
            "IMPROVED": "st-good",
            "OK": "st-ok",
            "TARGET_MISS": "st-warn",
            "REGRESSION": "st-bad",
        }.get(row["status"], "st-ok")
        audit_rows.append(
            f"<tr>"
            f"<td class='mono'>{html.escape(row['name'])}</td>"
            f"<td>{html.escape(row['label'])}</td>"
            f"<td class='mono num'>{row['before_ms']:.3f} <span class='rng'>[{row['base_min']:.2f}–{row['base_max']:.2f}]</span></td>"
            f"<td class='mono num'>{row['after_ms']:.3f} <span class='rng'>[{row['cand_min']:.2f}–{row['cand_max']:.2f}]</span></td>"
            f"<td class='mono num'>{fmt_speedup(row['speedup'])}</td>"
            f"<td class='mono num'>{row['regression_threshold']:.3f}</td>"
            f"<td><span class='st-chip {st_cls}'>{html.escape(row['status'])}</span></td>"
            f"</tr>"
        )

    reasons_block = ""
    if evaluation["reasons"]:
        chips = "".join(
            f'<span class="reason-chip">{html.escape(r)}</span>'
            for r in evaluation["reasons"]
        )
        reasons_block = f'<div class="reason-strip">{chips}</div>'

    base_host = baseline.get("host", {})
    cand_host = candidate.get("host", {})
    samples = candidate.get("samples") or baseline.get("samples") or {}
    short_sample = " · ".join((samples.get("short") or [])[:5])
    long_sample = " · ".join((samples.get("long") or [])[:2])
    axis_note = (
        f"分段线性刻度：0–16.67 ms 占 45%（红线 8.33 ms = 120Hz），16.67–{frame_max * 1.08:.0f} ms 占 55%"
        if piecewise
        else f"线性刻度：0–{max(12.0, frame_max * 1.12):.1f} ms（红线 8.33 ms = 120Hz）"
    )

    return f"""<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Owltype Performance Acceptance Board · {html.escape(evaluation['verdict'])}</title>
<style>
  :root {{
    --bg: #0b1120;
    --card: #111827;
    --card-2: #162033;
    --border: #1e293b;
    --ink: #f8fafc;
    --muted: #94a3b8;
    --before: #64748b;
    --good: #10b981;
    --good-bg: rgba(16, 185, 129, 0.14);
    --bad: #ef4444;
    --bad-bg: rgba(239, 68, 68, 0.15);
    --warn: #f59e0b;
    --warn-bg: rgba(245, 158, 11, 0.16);
  }}
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0;
    background: radial-gradient(circle at top right, #172554 0%, var(--bg) 42%);
    color: var(--ink);
    font-family: -apple-system, BlinkMacSystemFont, "SF Pro Display", "PingFang SC", sans-serif;
    padding: 24px;
    line-height: 1.45;
  }}
  .wrap {{ max-width: 1280px; margin: 0 auto; display: flex; flex-direction: column; gap: 18px; }}
  .hero {{
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 16px;
    padding: 20px 24px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
  }}
  .hero-left {{ display: flex; align-items: center; gap: 18px; flex-wrap: wrap; }}
  .verdict-badge {{
    font-size: 24px;
    font-weight: 800;
    letter-spacing: 0.02em;
    padding: 12px 22px;
    border-radius: 12px;
    color: #fff;
  }}
  .verdict-badge.pass {{ background: linear-gradient(135deg, #059669, #10b981); box-shadow: 0 8px 24px rgba(16,185,129,0.28); }}
  .verdict-badge.reject {{ background: linear-gradient(135deg, #b91c1c, #ef4444); box-shadow: 0 8px 24px rgba(239,68,68,0.32); }}
  .hero-meta h1 {{ margin: 0; font-size: 18px; font-weight: 700; }}
  .hero-sub {{ color: var(--muted); font-size: 13px; margin-top: 3px; }}
  .pills {{ display: flex; flex-wrap: wrap; gap: 8px; }}
  .pill {{
    display: inline-flex; align-items: center; gap: 6px;
    padding: 7px 12px; border-radius: 999px;
    font-size: 13px; font-weight: 600; font-family: "SF Mono", ui-monospace, Menlo, monospace;
    border: 1px solid transparent;
  }}
  .pill.ok {{ background: var(--good-bg); color: #6ee7b7; border-color: rgba(16,185,129,0.35); }}
  .pill.bad {{ background: var(--bad-bg); color: #fca5a5; border-color: rgba(239,68,68,0.4); }}
  .reason-strip {{ display: flex; flex-wrap: wrap; gap: 8px; }}
  .reason-chip {{
    background: var(--bad-bg); color: #fecaca; border: 1px solid rgba(239,68,68,0.35);
    padding: 5px 10px; border-radius: 8px; font-size: 12px;
    font-family: "SF Mono", ui-monospace, Menlo, monospace;
  }}
  .grid-2 {{ display: grid; grid-template-columns: 1.65fr 1fr; gap: 18px; }}
  @media (max-width: 960px) {{ .grid-2 {{ grid-template-columns: 1fr; }} }}
  .card {{
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 16px;
    padding: 20px 22px;
  }}
  .card-head {{ display: flex; justify-content: space-between; align-items: baseline; gap: 12px; margin-bottom: 14px; flex-wrap: wrap; }}
  .card-head h2 {{ margin: 0; font-size: 17px; font-weight: 700; }}
  .hint {{ color: var(--muted); font-size: 12px; }}
  .legend {{ display: flex; gap: 14px; font-size: 12px; color: var(--muted); align-items: center; }}
  .sw {{ display: inline-block; width: 10px; height: 10px; border-radius: 3px; margin-right: 5px; vertical-align: -1px; }}
  .sw.b {{ background: var(--before); }}
  .sw.a {{ background: var(--good); }}
  .sw.d {{ background: var(--bad); }}
  .bar-row {{
    display: grid;
    grid-template-columns: 185px 1fr 102px;
    align-items: center;
    gap: 14px;
    padding: 12px 0;
    border-top: 1px solid rgba(148,163,184,0.1);
  }}
  .bar-row:first-of-type {{ border-top: none; }}
  .row-title {{ font-size: 14px; font-weight: 600; }}
  .row-key {{ font-size: 11px; color: var(--muted); font-family: "SF Mono", ui-monospace, Menlo, monospace; }}
  .track {{ display: grid; grid-template-columns: 1fr 82px; gap: 10px; align-items: center; background: #0f172a; border-radius: 8px; padding: 8px 10px; }}
  .bar-area {{ position: relative; display: flex; flex-direction: column; gap: 6px; padding: 2px 0; }}
  .bar-slot {{ height: 14px; position: relative; z-index: 4; }}
  .val-col {{ display: flex; flex-direction: column; gap: 4px; text-align: right; }}
  .deadline-line {{ position: absolute; top: -4px; bottom: -4px; width: 2px; background: var(--bad); z-index: 5; box-shadow: 0 0 8px rgba(239,68,68,0.6); }}
  .knee-line {{ position: absolute; top: -4px; bottom: -4px; width: 1px; border-left: 1px dashed rgba(148,163,184,0.35); z-index: 2; }}
  .bar-line {{ display: flex; align-items: center; gap: 8px; margin: 4px 0; position: relative; z-index: 4; }}
  .bar {{ height: 14px; border-radius: 4px; min-width: 4px; flex-shrink: 0; }}
  .bar.before {{ background: var(--before); }}
  .bar.after {{ background: linear-gradient(90deg, #059669, #34d399); }}
  .bar.after.regr {{ background: linear-gradient(90deg, #b91c1c, #f87171); }}
  .val {{ font-size: 12px; font-family: "SF Mono", ui-monospace, Menlo, monospace; white-space: nowrap; }}
  .before-val {{ color: #cbd5e1; }}
  .after-val {{ color: #6ee7b7; font-weight: 700; }}
  .regr-val {{ color: #fca5a5; font-weight: 700; }}
  .sp-col {{ text-align: right; }}
  .sp-badge {{
    display: inline-block; padding: 4px 10px; border-radius: 999px;
    font-size: 12px; font-weight: 700; font-family: "SF Mono", ui-monospace, Menlo, monospace;
    white-space: nowrap;
  }}
  .sp-badge.good {{ background: var(--good-bg); color: #6ee7b7; }}
  .sp-badge.bad {{ background: var(--bad-bg); color: #fca5a5; }}
  .sp-badge.warn {{ background: var(--warn-bg); color: #fcd34d; }}
  .sp-badge.flat {{ background: rgba(148,163,184,0.16); color: #cbd5e1; }}
  .open-item {{ padding: 12px 0; border-top: 1px solid rgba(148,163,184,0.1); }}
  .open-item:first-of-type {{ border-top: none; padding-top: 2px; }}
  .open-head {{ display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px; }}
  .replay-grid {{ display: grid; grid-template-columns: 1fr 1fr; gap: 16px; }}
  @media (max-width: 800px) {{ .replay-grid {{ grid-template-columns: 1fr; }} }}
  .replay-box {{ background: var(--card-2); border: 1px solid var(--border); border-radius: 12px; padding: 14px 16px; }}
  .replay-top {{ display: flex; justify-content: space-between; align-items: center; margin-bottom: 10px; }}
  .replay-title {{ font-size: 14px; font-weight: 700; }}
  .replay-stat {{ font-size: 12px; color: var(--muted); font-family: "SF Mono", ui-monospace, Menlo, monospace; }}
  .cold-track {{ height: 12px; background: #0b1120; border-radius: 6px; overflow: hidden; margin-bottom: 12px; }}
  .cold-fill {{ height: 100%; border-radius: 6px; }}
  .cold-fill.old {{ background: linear-gradient(90deg, #b91c1c, #f59e0b); animation: coldBefore {cycle_ms}ms linear infinite; }}
  .cold-fill.new {{ background: linear-gradient(90deg, #059669, #34d399); animation: coldAfter {cycle_ms}ms linear infinite; }}
  .ticks {{ display: grid; grid-template-columns: repeat(8, 1fr); gap: 8px; height: 28px; align-items: end; }}
  .tick {{ height: 100%; border-radius: 5px; transform-origin: bottom; }}
  .tick.stutter {{ background: linear-gradient(180deg, #ef4444, #991b1b); }}
  .tick.smooth {{ background: linear-gradient(180deg, #34d399, #059669); }}
  .slice-grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(340px, 1fr)); gap: 12px; }}
  .slice-card {{ background: var(--card-2); border: 1px solid var(--border); border-radius: 12px; padding: 12px 14px; }}
  .slice-card.drop {{ border-color: rgba(239,68,68,0.55); background: rgba(127,29,29,0.22); }}
  .slice-top {{ display: flex; justify-content: space-between; align-items: center; gap: 10px; margin-bottom: 8px; }}
  .slice-name {{ font-weight: 700; font-size: 14px; }}
  .slice-sub {{ display: flex; justify-content: space-between; gap: 10px; font-size: 12px; color: var(--muted); flex-wrap: wrap; }}
  .diff-pill {{ background: rgba(148,163,184,0.14); color: #e2e8f0; padding: 2px 7px; border-radius: 6px; font-family: "SF Mono", ui-monospace, Menlo, monospace; }}
  .mono {{ font-family: "SF Mono", ui-monospace, Menlo, monospace; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 12px; }}
  th, td {{ text-align: left; padding: 7px 10px; border-bottom: 1px solid rgba(148,163,184,0.1); }}
  th {{ color: var(--muted); font-weight: 600; }}
  td.num, th.num {{ text-align: right; }}
  .rng {{ color: var(--muted); font-size: 11px; }}
  .st-chip {{ padding: 2px 8px; border-radius: 999px; font-size: 11px; font-weight: 700; font-family: "SF Mono", ui-monospace, Menlo, monospace; }}
  .st-good {{ background: var(--good-bg); color: #6ee7b7; }}
  .st-ok {{ background: rgba(148,163,184,0.16); color: #cbd5e1; }}
  .st-warn {{ background: var(--warn-bg); color: #fcd34d; }}
  .st-bad {{ background: var(--bad-bg); color: #fca5a5; }}
  .foot-meta {{ margin-top: 12px; color: var(--muted); font-size: 12px; display: flex; flex-wrap: wrap; gap: 16px; }}
  {keyframes_css}
</style>
</head>
<body>
<div class="wrap">
  <header class="hero">
    <div class="hero-left">
      <div class="verdict-badge {'pass' if passed else 'reject'}">
        {'PASS · 可合入' if passed else 'REJECT · 含负收益或破不变量'}
      </div>
      <div class="hero-meta">
        <h1>{html.escape(headline)}</h1>
        <div class="hero-sub">
          {html.escape(str(baseline.get('label', 'baseline')))} ({html.escape(str(baseline.get('git_sha', ''))[:10])})
          → {html.escape(str(candidate.get('label', 'candidate')))} ({html.escape(str(candidate.get('git_sha', ''))[:10])})
        </div>
      </div>
    </div>
    <div class="pills">{pills_html}</div>
  </header>
  {reasons_block}

  <div class="grid-2">
    <section class="card">
      <div class="card-head">
        <h2>120Hz 帧预算对比 · 红线 8.33 ms</h2>
        <div class="legend">
          <span><i class="sw b"></i>Before</span>
          <span><i class="sw a"></i>After</span>
          <span><i class="sw d"></i>8.33 ms (120Hz)</span>
        </div>
      </div>
      <div class="hint" style="margin-bottom:8px">{html.escape(axis_note)}</div>
      {frame_rows_html}
    </section>

    <section class="card">
      <div class="card-head">
        <h2>会话冷启 · 热开 · 宿主税</h2>
        <span class="hint">同卷 APFS clonefile 实测</span>
      </div>
      {open_rows_html}
    </section>
  </div>

  <section class="card">
    <div class="card-head">
      <h2>1:1 真实时间轴体感回放（同步周期 {cycle_ms} ms）</h2>
      <span class="hint">纯 CSS 1:1 毫秒时序：红条=冷启卡顿/超 8.33 ms 抖动，绿条=瞬时就绪/120Hz 顺滑</span>
    </div>
    <div class="replay-grid">
      <div class="replay-box">
        <div class="replay-top">
          <span class="replay-title">Before · 优化前</span>
          <span class="replay-stat">冷启 {fmt_ms(before_cold)} · 按键 p95 {fmt_ms(before_key)}</span>
        </div>
        <div class="cold-track"><div class="cold-fill old"></div></div>
        <div class="ticks">{ticks_before}</div>
      </div>
      <div class="replay-box">
        <div class="replay-top">
          <span class="replay-title">After · 优化后</span>
          <span class="replay-stat">冷启 {fmt_ms(after_cold)} · 按键 p95 {fmt_ms(after_key)}</span>
        </div>
        <div class="cold-track"><div class="cold-fill new"></div></div>
        <div class="ticks">{ticks_after}</div>
      </div>
    </div>
  </section>

  {slices_html}

  <section class="card">
    <div class="card-head">
      <h2>全量指标与环境审计（Raw Audit）</h2>
      <span class="hint">rounds: base={baseline.get('rounds', '?')} / cand={candidate.get('rounds', '?')} · errors: base={evaluation['errors']['baseline']} / cand={evaluation['errors']['candidate']}</span>
    </div>
    <table>
      <thead>
        <tr>
          <th>Metric</th>
          <th>说明</th>
          <th class="num">Before Median [min–max]</th>
          <th class="num">After Median [min–max]</th>
          <th class="num">Speedup</th>
          <th class="num">Regr Limit</th>
          <th>Status</th>
        </tr>
      </thead>
      <tbody>{''.join(audit_rows)}</tbody>
    </table>
    <div class="foot-meta">
      <span>CPU: {html.escape(str(cand_host.get('cpu', base_host.get('cpu', 'unknown'))))} ({cand_host.get('cores', base_host.get('cores', '?'))} cores)</span>
      <span>Load 1m: base={base_host.get('load_1m', '?')} / cand={cand_host.get('load_1m', '?')}</span>
      <span>Timestamp: {html.escape(str(candidate.get('timestamp', '')))}</span>
      {f'<span>短词样本: {html.escape(short_sample)}</span>' if short_sample else ''}
      {f'<span>长句样本: {html.escape(long_sample)}</span>' if long_sample else ''}
    </div>
  </section>
</div>
</body>
</html>
"""


SWIFT_MEASURE_SOURCE = r"""
import AppKit
import Darwin
import Foundation

struct BenchConfig: Decodable {
  let resources: String
  let workDir: String
  let rounds: Int
  let keyboardModelPath: String
  let keyboardModelSha256: String
  let settledModelPath: String
  let settledModelSha256: String
  let corpusShort: [String]
  let corpusLong: [String]
}

struct SnapshotDTO: Decodable {
  let ok: Bool
  let raw_input: String?
  let committed_text: String?
  let candidates: [CandidateDTO]?
}

struct CandidateDTO: Decodable {
  let text: String
}

struct RerankModelStatus: Decodable {
  let enabled: Bool?
  let state: String?
  let attached: Bool?
  let error: String?
}

struct RerankStatusDTO: Decodable {
  let keyboard: RerankModelStatus?
  let settled: RerankModelStatus?
}

struct SettledRespDTO: Decodable {
  let status: String?
  let token: UInt64?
  let current: Bool?
  let moved: Bool?
  let error: String?
}

struct AppCoreOK: Decodable {
  let ok: Bool
}

struct BenchOutput: Encodable {
  let errors: Int
  let errorMessages: [String]
  let samples: [String: [String]]
  let runs: [String: [Double]]
}

@inline(__always)
func nowNs() -> UInt64 {
  clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
}

@inline(__always)
func elapsedMs(_ start: UInt64, _ end: UInt64) -> Double {
  Double(end &- start) / 1_000_000.0
}

func percentile(_ values: [Double], _ p: Double) -> Double {
  guard !values.isEmpty else { return 0.0 }
  let sorted = values.sorted()
  let idx = p * Double(sorted.count - 1)
  let lo = Int(floor(idx))
  let hi = Int(ceil(idx))
  if lo == hi { return sorted[lo] }
  return sorted[lo] + (sorted[hi] - sorted[lo]) * (idx - Double(lo))
}

func containsCJK(_ text: String) -> Bool {
  for scalar in text.unicodeScalars {
    let v = scalar.value
    if (0x4E00...0x9FFF).contains(v) || (0x3400...0x4DBF).contains(v) {
      return true
    }
  }
  return false
}

var totalErrors = 0
var errorLog: [String] = []

func recordError(_ message: String) {
  totalErrors += 1
  if errorLog.count < 32 {
    errorLog.append(message)
  }
  fputs("BENCH ERROR: \(message)\n", stderr)
}

func createSession(res: String, userDir: String, cacheDir: String, gen: String) -> (OpaquePointer?, Double) {
  var errPtr: UnsafeMutablePointer<CChar>?
  let t0 = nowNs()
  let session = res.withCString { resC in
    userDir.withCString { uC in
      cacheDir.withCString { cC in
        gen.withCString { gC in
          owl_msime_session_create_with_auxiliary_resources(resC, resC, uC, cC, gC, 9, &errPtr)
        }
      }
    }
  }
  let t1 = nowNs()
  if let e = errPtr {
    recordError("session create(\(gen)) error: \(String(cString: e))")
    owl_msime_string_free(e)
  }
  if session == nil {
    recordError("session create(\(gen)) returned nil")
  }
  return (session, elapsedMs(t0, t1))
}

func sendAction(_ session: OpaquePointer, _ jsonStr: String) -> (SnapshotDTO?, Double) {
  let t0 = nowNs()
  let raw = jsonStr.withCString { cStr in
    owl_msime_session_handle_action_json(session, cStr)
  }
  let t1 = nowNs()
  guard let raw else {
    recordError("handle_action_json returned nil for \(jsonStr)")
    return (nil, elapsedMs(t0, t1))
  }
  defer { owl_msime_string_free(raw) }
  let data = Data(bytes: raw, count: strlen(raw))
  guard let dto = try? JSONDecoder().decode(SnapshotDTO.self, from: data) else {
    recordError("failed to decode action response for \(jsonStr)")
    return (nil, elapsedMs(t0, t1))
  }
  return (dto, elapsedMs(t0, t1))
}

func runCorpus(_ session: OpaquePointer, words: [String], captureSamples: Bool) -> ([Double], [String]) {
  var keyLatencies: [Double] = []
  var committedSamples: [String] = []

  for word in words {
    for ch in word {
      let action = "{\"op\":\"insert\",\"ch\":\"\(ch)\"}"
      let (dto, dt) = sendAction(session, action)
      keyLatencies.append(dt)
      if let dto {
        if !dto.ok {
          recordError("insert \(ch) in \(word) not ok")
        }
        if (dto.candidates ?? []).isEmpty {
          recordError("empty candidates on \(word) after \(ch)")
        }
      }
    }

    var committed = ""
    for _ in 0..<12 {
      let (dto, _) = sendAction(session, "{\"op\":\"space\"}")
      guard let dto else { break }
      if !dto.ok {
        recordError("space commit failed for \(word)")
        break
      }
      if let text = dto.committed_text, !text.isEmpty {
        committed += text
      }
      if (dto.raw_input ?? "").isEmpty {
        break
      }
    }
    _ = sendAction(session, "{\"op\":\"clear\"}")
    if committed.isEmpty || !containsCJK(committed) {
      recordError("non-Chinese or empty commit for \(word): '\(committed)'")
    }
    if captureSamples {
      committedSamples.append(committed)
    }
  }
  return (keyLatencies, committedSamples)
}

func configureAndWaitRerank(
  _ session: OpaquePointer,
  keyboardEnabled: Bool,
  keyboardPath: String,
  keyboardSha: String,
  settledEnabled: Bool,
  settledPath: String,
  settledSha: String
) -> Bool {
  let payload: [String: Any] = [
    "keyboard": [
      "enabled": keyboardEnabled,
      "path": keyboardEnabled ? keyboardPath : "",
      "source": "bench",
      "version": "1",
      "expected_sha256": keyboardEnabled ? keyboardSha : "",
    ],
    "settled": [
      "enabled": settledEnabled,
      "path": settledEnabled ? settledPath : "",
      "source": "bench",
      "version": "1",
      "expected_sha256": settledEnabled ? settledSha : "",
    ],
  ]
  guard let data = try? JSONSerialization.data(withJSONObject: payload),
        let str = String(data: data, encoding: .utf8) else {
    recordError("failed to encode rerank config")
    return false
  }
  let raw = str.withCString { owl_msime_session_configure_rerank_json(session, $0) }
  if let raw { owl_msime_string_free(raw) } else {
    recordError("configure_rerank_json returned nil")
    return false
  }

  let deadline = nowNs() &+ 30_000_000_000
  while nowNs() < deadline {
    guard let sRaw = owl_msime_session_rerank_status_json(session) else {
      recordError("rerank_status_json returned nil")
      return false
    }
    let sData = Data(bytes: sRaw, count: strlen(sRaw))
    owl_msime_string_free(sRaw)
    guard let status = try? JSONDecoder().decode(RerankStatusDTO.self, from: sData) else {
      recordError("failed to decode rerank status")
      return false
    }
    let target = keyboardEnabled ? status.keyboard : status.settled
    let state = target?.state ?? "unknown"
    if state == "ready" && target?.attached == true {
      return true
    }
    if state != "loading" {
      recordError("rerank model entered state=\(state) err=\(target?.error ?? "")")
      return false
    }
    usleep(5_000)
  }
  recordError("timed out waiting for rerank model")
  return false
}

func measureSettledCorpus(_ session: OpaquePointer, sentences: [String]) -> [Double] {
  var latencies: [Double] = []
  for sentence in sentences {
    for ch in sentence {
      let (dto, _) = sendAction(session, "{\"op\":\"insert\",\"ch\":\"\(ch)\"}")
      if dto?.ok != true || (dto?.candidates ?? []).isEmpty {
        recordError("settled setup insert failed for \(sentence)")
      }
    }
    let t0 = nowNs()
    guard let startRaw = owl_msime_session_start_settled_rerank_json(session) else {
      recordError("start_settled_rerank_json returned nil")
      _ = sendAction(session, "{\"op\":\"clear\"}")
      continue
    }
    let startData = Data(bytes: startRaw, count: strlen(startRaw))
    owl_msime_string_free(startRaw)
    let startResp = try? JSONDecoder().decode(SettledRespDTO.self, from: startData)
    if let err = startResp?.error {
      recordError("start_settled error: \(err)")
    }
    if startResp?.status == "pending", let token = startResp?.token {
      let deadline = nowNs() &+ 15_000_000_000
      var done = false
      while nowNs() < deadline {
        guard let pollRaw = owl_msime_session_poll_settled_rerank_json(session, token, true) else {
          recordError("poll_settled_rerank_json returned nil")
          break
        }
        let pollData = Data(bytes: pollRaw, count: strlen(pollRaw))
        owl_msime_string_free(pollRaw)
        let pollResp = try? JSONDecoder().decode(SettledRespDTO.self, from: pollData)
        if let err = pollResp?.error {
          recordError("poll_settled error: \(err)")
          done = true
          break
        }
        if pollResp?.status == "done" {
          done = true
          break
        }
        usleep(100)
      }
      if !done {
        recordError("settled rerank timed out for \(sentence)")
      }
    }
    let t1 = nowNs()
    latencies.append(elapsedMs(t0, t1))
    _ = sendAction(session, "{\"op\":\"clear\"}")
  }
  return latencies
}

func appCallOK(_ abi: UInt32, _ reqBytes: Data) -> Bool {
  let ptr = reqBytes.withUnsafeBytes { buf in
    owl_app_call(abi, buf.bindMemory(to: UInt8.self).baseAddress, buf.count)
  }
  guard let ptr else { return false }
  defer { owl_msime_string_free(ptr) }
  let data = Data(bytes: ptr, count: strlen(ptr))
  return (try? JSONDecoder().decode(AppCoreOK.self, from: data))?.ok == true
}

func measureHostTaxMs() -> Double {
  let abi = owl_app_abi_version()
  let expansionInit = Data("{\"kind\":\"automaticExpansion\",\"args\":{}}".utf8)
  var initResp: UnsafeMutablePointer<CChar>?
  let expansionHandle = expansionInit.withUnsafeBytes { buf in
    owl_app_session_new(abi, buf.bindMemory(to: UInt8.self).baseAddress, buf.count, &initResp)
  }
  if let initResp { owl_msime_string_free(initResp) }
  guard let expansionHandle else {
    recordError("owl_app_session_new(automaticExpansion) returned nil")
    return 0.0
  }
  defer { owl_app_session_free(expansionHandle) }

  let classifyReq = Data(
    "{\"operation\":\"pure_rule\",\"rule\":\"user_action_classify\",\"args\":{\"event\":{\"event_type\":\"key_down\",\"key_code\":0,\"characters\":\"a\",\"characters_ignoring_modifiers\":\"a\",\"modifier_flags\":0,\"last_modifiers\":0}}}".utf8
  )
  let emptyReq = Data("{\"event\":\"empty\",\"args\":{}}".utf8)
  let candIDReq = Data(
    "{\"operation\":\"template_rule\",\"rule\":\"library_candidate_id\",\"args\":{\"text\":\"你好\"}}".utf8
  )

  let suite = UserDefaults(suiteName: "im.owltype.perf.bench.\(UUID().uuidString)")!
  let keys = (0..<30).map { "bench_pref_\($0)" }
  for k in keys { suite.set("default", forKey: k) }

  struct MiniPref: Encodable { let pageSize: Int; let mode: String; let font: String }
  let samplePref = MiniPref(pageSize: 9, mode: "quanpin", font: "system")

  var samples: [Double] = []
  samples.reserveCapacity(40)
  for iter in 0..<40 {
    let t0 = nowNs()
    if !appCallOK(abi, classifyReq) && iter == 0 {
      recordError("host_tax user_action_classify failed")
    }
    for _ in 0..<2 {
      let r = emptyReq.withUnsafeBytes { buf in
        owl_app_session_call(expansionHandle, buf.bindMemory(to: UInt8.self).baseAddress, buf.count)
      }
      if let r { owl_msime_string_free(r) } else if iter == 0 {
        recordError("host_tax automaticExpansion empty failed")
      }
    }
    for _ in 0..<9 {
      if !appCallOK(abi, candIDReq) && iter == 0 {
        recordError("host_tax library_candidate_id failed")
      }
    }
    var acc = 0
    for k in keys {
      acc &+= suite.string(forKey: k)?.utf8.count ?? 0
    }
    let encoded = try? JSONEncoder().encode(samplePref)
    acc &+= encoded?.count ?? 0
    let families = NSFontManager.shared.availableFontFamilies
    acc &+= families.count
    if acc == -1 { fputs("", stderr) }
    let t1 = nowNs()
    samples.append(elapsedMs(t0, t1))
  }
  return percentile(samples, 0.50)
}

let args = CommandLine.arguments
guard args.count == 2 else {
  fputs("usage: bench <config.json>\n", stderr)
  exit(2)
}

let configData = try Data(contentsOf: URL(fileURLWithPath: args[1]))
let config = try JSONDecoder().decode(BenchConfig.self, from: configData)
let fm = FileManager.default

var metricRuns: [String: [Double]] = [
  "cold_stage_open_ms": [],
  "warm_gen_open_ms": [],
  "short_cold_p50_ms": [],
  "short_cold_p95_ms": [],
  "short_cold_p99_ms": [],
  "long_cold_p50_ms": [],
  "long_cold_p95_ms": [],
  "long_cold_p99_ms": [],
  "kb_model_cold_p50_ms": [],
  "kb_model_cold_p95_ms": [],
  "kb_model_warm_p95_ms": [],
  "kb_model_warm_p99_ms": [],
  "settled_model_p50_ms": [],
  "settled_model_p95_ms": [],
  "host_tax_ms": [],
]
var shortSamples: [String] = []
var longSamples: [String] = []

for round in 0..<config.rounds {
  let roundRoot = URL(fileURLWithPath: config.workDir).appendingPathComponent("round-\(round)", isDirectory: true)
  let userDir = roundRoot.appendingPathComponent("user", isDirectory: true).path
  let cacheDir = roundRoot.appendingPathComponent("cache", isDirectory: true).path
  try fm.createDirectory(atPath: userDir, withIntermediateDirectories: true)
  try fm.createDirectory(atPath: cacheDir, withIntermediateDirectories: true)
  let gen = "g-\(round)"

  _ = owl_msime_engine_finalize()
  let (sCold, coldMs) = createSession(res: config.resources, userDir: userDir, cacheDir: cacheDir, gen: gen)
  metricRuns["cold_stage_open_ms", default: []].append(coldMs)
  if let sCold { owl_msime_session_destroy(sCold) }

  _ = owl_msime_engine_finalize()
  let (sWarm, warmMs) = createSession(res: config.resources, userDir: userDir, cacheDir: cacheDir, gen: gen)
  metricRuns["warm_gen_open_ms", default: []].append(warmMs)
  if let sWarm { owl_msime_session_destroy(sWarm) }

  _ = owl_msime_engine_finalize()
  let (sShort, _) = createSession(res: config.resources, userDir: userDir, cacheDir: cacheDir, gen: gen)
  if let sShort {
    let (lat, samples) = runCorpus(sShort, words: config.corpusShort, captureSamples: round == 0)
    if round == 0 { shortSamples = samples }
    metricRuns["short_cold_p50_ms", default: []].append(percentile(lat, 0.50))
    metricRuns["short_cold_p95_ms", default: []].append(percentile(lat, 0.95))
    metricRuns["short_cold_p99_ms", default: []].append(percentile(lat, 0.99))
    owl_msime_session_destroy(sShort)
  }

  _ = owl_msime_engine_finalize()
  let (sLong, _) = createSession(res: config.resources, userDir: userDir, cacheDir: cacheDir, gen: gen)
  if let sLong {
    let (lat, samples) = runCorpus(sLong, words: config.corpusLong, captureSamples: round == 0)
    if round == 0 { longSamples = samples }
    metricRuns["long_cold_p50_ms", default: []].append(percentile(lat, 0.50))
    metricRuns["long_cold_p95_ms", default: []].append(percentile(lat, 0.95))
    metricRuns["long_cold_p99_ms", default: []].append(percentile(lat, 0.99))
    owl_msime_session_destroy(sLong)
  }

  _ = owl_msime_engine_finalize()
  let (sKb, _) = createSession(res: config.resources, userDir: userDir, cacheDir: cacheDir, gen: gen)
  if let sKb {
    if configureAndWaitRerank(
      sKb,
      keyboardEnabled: true,
      keyboardPath: config.keyboardModelPath,
      keyboardSha: config.keyboardModelSha256,
      settledEnabled: false,
      settledPath: "",
      settledSha: ""
    ) {
      let (coldLat, _) = runCorpus(sKb, words: config.corpusShort, captureSamples: false)
      let (warmLat, _) = runCorpus(sKb, words: config.corpusShort, captureSamples: false)
      metricRuns["kb_model_cold_p50_ms", default: []].append(percentile(coldLat, 0.50))
      metricRuns["kb_model_cold_p95_ms", default: []].append(percentile(coldLat, 0.95))
      metricRuns["kb_model_warm_p95_ms", default: []].append(percentile(warmLat, 0.95))
      metricRuns["kb_model_warm_p99_ms", default: []].append(percentile(warmLat, 0.99))
    }
    owl_msime_session_destroy(sKb)
  }

  _ = owl_msime_engine_finalize()
  let (sSettled, _) = createSession(res: config.resources, userDir: userDir, cacheDir: cacheDir, gen: gen)
  if let sSettled {
    if configureAndWaitRerank(
      sSettled,
      keyboardEnabled: false,
      keyboardPath: "",
      keyboardSha: "",
      settledEnabled: true,
      settledPath: config.settledModelPath,
      settledSha: config.settledModelSha256
    ) {
      let settledLat = measureSettledCorpus(sSettled, sentences: config.corpusLong)
      metricRuns["settled_model_p50_ms", default: []].append(percentile(settledLat, 0.50))
      metricRuns["settled_model_p95_ms", default: []].append(percentile(settledLat, 0.95))
    }
    owl_msime_session_destroy(sSettled)
  }

  metricRuns["host_tax_ms", default: []].append(measureHostTaxMs())

  _ = owl_msime_engine_finalize()
  try? fm.removeItem(at: roundRoot)
}

let output = BenchOutput(
  errors: totalErrors,
  errorMessages: errorLog,
  samples: ["short": shortSamples, "long": longSamples],
  runs: metricRuns
)
let encoder = JSONEncoder()
encoder.outputFormatting = [.sortedKeys]
let outData = try encoder.encode(output)
FileHandle.standardOutput.write(outData)
"""


SWIFT_RENDER_SOURCE = r"""
import AppKit
import CoreGraphics
import Foundation

struct RenderMetric: Decodable {
  let name: String
  let label: String
  let before_ms: Double
  let after_ms: Double
  let speedup: Double
  let status: String
}

struct RenderSlice: Decodable {
  let name: String
  let metric: String
  let before_ms: Double
  let after_ms: Double
  let speedup: Double
  let lines_added: Int
  let lines_deleted: Int
  let verdict: String
}

struct RenderPill: Decodable {
  let label: String
  let ok: Bool
}

struct RenderPayload: Decodable {
  let passed: Bool
  let verdictTitle: String
  let headline: String
  let subtitle: String
  let footerLeft: String
  let footerRight: String
  let axisNote: String
  let frameMax: Double
  let budgetPos: Double
  let piecewise: Bool
  let kneePos: Double
  let pills: [RenderPill]
  let frameRows: [RenderMetric]
  let openRows: [RenderMetric]
  let slices: [RenderSlice]
  let allMetrics: [RenderMetric]
}

func color(_ hex: UInt32, _ alpha: CGFloat = 1.0) -> NSColor {
  NSColor(
    srgbRed: CGFloat((hex >> 16) & 0xFF) / 255.0,
    green: CGFloat((hex >> 8) & 0xFF) / 255.0,
    blue: CGFloat(hex & 0xFF) / 255.0,
    alpha: alpha
  )
}

func fontUI(_ size: CGFloat, weight: NSFont.Weight = .regular) -> NSFont {
  NSFont.systemFont(ofSize: size, weight: weight)
}

func fontMono(_ size: CGFloat, weight: NSFont.Weight = .regular) -> NSFont {
  NSFont.monospacedSystemFont(ofSize: size, weight: weight)
}

func fillRounded(_ rect: NSRect, radius: CGFloat, fill: NSColor, stroke: NSColor? = nil, lineWidth: CGFloat = 1.5) {
  let path = NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius)
  fill.setFill()
  path.fill()
  if let stroke {
    stroke.setStroke()
    path.lineWidth = lineWidth
    path.stroke()
  }
}

func drawText(
  _ text: String,
  in rect: NSRect,
  font: NSFont,
  color fg: NSColor,
  alignment: NSTextAlignment = .left,
  wrap: Bool = false
) {
  let style = NSMutableParagraphStyle()
  style.alignment = alignment
  style.lineBreakMode = wrap ? .byWordWrapping : .byTruncatingTail
  let attrs: [NSAttributedString.Key: Any] = [
    .font: font,
    .foregroundColor: fg,
    .paragraphStyle: style,
  ]
  NSString(string: text).draw(in: rect, withAttributes: attrs)
}

func fmtMs(_ v: Double) -> String {
  if v >= 100.0 { return String(format: "%.1f ms", v) }
  if v > 0.0 && v < 0.1 { return String(format: "%.3f ms", v) }
  return String(format: "%.2f ms", v)
}

func fmtSpeedup(_ s: Double) -> String {
  if s >= 100.0 { return String(format: "%.0f×", s) }
  if s >= 10.0 { return String(format: "%.1f×", s) }
  return String(format: "%.2f×", s)
}

func scaleFrac(_ v: Double, frameMax: Double, piecewise: Bool) -> Double {
  let clamped = max(0.0, v)
  if !piecewise {
    let cap = max(12.0, frameMax * 1.12)
    return min(1.0, clamped / cap)
  }
  let knee = 16.67
  let cap = max(32.0, frameMax * 1.08)
  if clamped <= knee {
    return 0.45 * (clamped / knee)
  }
  return min(1.0, 0.45 + 0.55 * ((clamped - knee) / max(cap - knee, 1e-6)))
}

let args = CommandLine.arguments
guard args.count == 3 else {
  fputs("usage: render-board <payload.json> <out.png>\n", stderr)
  exit(2)
}

let payloadData = try Data(contentsOf: URL(fileURLWithPath: args[1]))
let payload = try JSONDecoder().decode(RenderPayload.self, from: payloadData)

let width = 2200
let height = 1400
guard let rep = NSBitmapImageRep(
  bitmapDataPlanes: nil,
  pixelsWide: width,
  pixelsHigh: height,
  bitsPerSample: 8,
  samplesPerPixel: 4,
  hasAlpha: true,
  isPlanar: false,
  colorSpaceName: .deviceRGB,
  bytesPerRow: 0,
  bitsPerPixel: 0
) else {
  fputs("failed to allocate bitmap\n", stderr)
  exit(1)
}
rep.size = NSSize(width: width, height: height)

guard let baseCtx = NSGraphicsContext(bitmapImageRep: rep) else {
  fputs("failed to create graphics context\n", stderr)
  exit(1)
}
NSGraphicsContext.saveGraphicsState()
let cg = baseCtx.cgContext
cg.translateBy(x: 0, y: CGFloat(height))
cg.scaleBy(x: 1, y: -1)
let flippedCtx = NSGraphicsContext(cgContext: cg, flipped: true)
NSGraphicsContext.current = flippedCtx
flippedCtx.shouldAntialias = true

let bg = color(0x0B1120)
let cardBg = color(0x111827)
let cardInner = color(0x162033)
let trackBg = color(0x0F172A)
let borderCol = color(0x1E293B)
let ink = color(0xF8FAFC)
let muted = color(0x94A3B8)
let beforeCol = color(0x64748B)
let goodCol = color(0x10B981)
let goodInk = color(0x6EE7B7)
let goodBg = color(0x10B981, 0.16)
let badCol = color(0xEF4444)
let badInk = color(0xFCA5A5)
let badBg = color(0xEF4444, 0.18)
let warnInk = color(0xFCD34D)
let warnBg = color(0xF59E0B, 0.18)

bg.setFill()
NSRect(x: 0, y: 0, width: width, height: height).fill()

let headerRect = NSRect(x: 56, y: 40, width: 2088, height: 156)
fillRounded(headerRect, radius: 20, fill: cardBg, stroke: borderCol, lineWidth: 2)

let badgeRect = NSRect(x: 84, y: 64, width: 492, height: 68)
fillRounded(badgeRect, radius: 14, fill: payload.passed ? color(0x059669) : color(0xDC2626))
drawText(payload.verdictTitle, in: NSRect(x: 96, y: payload.passed ? 78 : 80, width: 468, height: 42),
         font: fontUI(payload.passed ? 30 : 25, weight: .heavy), color: .white, alignment: .center)

if payload.passed {
  drawText(payload.headline, in: NSRect(x: 600, y: 76, width: 716, height: 44),
           font: fontUI(26, weight: .bold), color: ink)
} else {
  drawText(payload.headline, in: NSRect(x: 600, y: 66, width: 716, height: 64),
           font: fontUI(19, weight: .semibold), color: badInk, wrap: true)
}
drawText(payload.subtitle, in: NSRect(x: 84, y: 148, width: 1220, height: 30),
         font: fontMono(17, weight: .regular), color: muted)

for (idx, pill) in payload.pills.prefix(4).enumerated() {
  let col = idx % 2
  let row = idx / 2
  let px = 1336 + col * 392
  let py = 64 + row * 58
  let pRect = NSRect(x: px, y: py, width: 376, height: 46)
  fillRounded(
    pRect,
    radius: 23,
    fill: pill.ok ? goodBg : badBg,
    stroke: pill.ok ? color(0x10B981, 0.45) : color(0xEF4444, 0.55),
    lineWidth: 1.5
  )
  let prefix = pill.ok ? "✓  " : "✗  "
  drawText(prefix + pill.label, in: NSRect(x: px + 18, y: py + 11, width: 340, height: 26),
           font: fontMono(18, weight: .semibold), color: pill.ok ? goodInk : badInk, alignment: .center)
}

let leftCard = NSRect(x: 56, y: 222, width: 1360, height: 626)
fillRounded(leftCard, radius: 20, fill: cardBg, stroke: borderCol, lineWidth: 2)
drawText("120Hz 帧预算对比 · 红线 8.33 ms", in: NSRect(x: 88, y: 246, width: 640, height: 38),
         font: fontUI(26, weight: .bold), color: ink)
drawText(payload.axisNote, in: NSRect(x: 88, y: 286, width: 920, height: 24),
         font: fontUI(15, weight: .regular), color: muted)

let legY: CGFloat = 256
fillRounded(NSRect(x: 1028, y: legY + 3, width: 14, height: 14), radius: 3, fill: beforeCol)
drawText("Before", in: NSRect(x: 1048, y: legY, width: 70, height: 22), font: fontUI(15, weight: .medium), color: muted)
fillRounded(NSRect(x: 1126, y: legY + 3, width: 14, height: 14), radius: 3, fill: goodCol)
drawText("After", in: NSRect(x: 1146, y: legY, width: 64, height: 22), font: fontUI(15, weight: .medium), color: muted)
fillRounded(NSRect(x: 1216, y: legY + 3, width: 14, height: 14), radius: 3, fill: badCol)
drawText("8.33 ms", in: NSRect(x: 1236, y: legY, width: 110, height: 22), font: fontMono(15, weight: .semibold), color: badInk)

let trackX: CGFloat = 404
let trackW: CGFloat = 796
let barOriginX: CGFloat = trackX + 14
let valColW: CGFloat = 116
let barSpanW: CGFloat = trackW - valColW - 34
let valColX: CGFloat = barOriginX + barSpanW + 10
let chartTopY: CGFloat = 326
let rowH: CGFloat = 118
let deadlineX = barOriginX + CGFloat(payload.budgetPos) * barSpanW

for (idx, row) in payload.frameRows.prefix(4).enumerated() {
  let ry = chartTopY + CGFloat(idx) * rowH
  if idx > 0 {
    let sep = NSBezierPath()
    sep.move(to: NSPoint(x: 88, y: ry - 6))
    sep.line(to: NSPoint(x: 1384, y: ry - 6))
    color(0x94A3B8, 0.14).setStroke()
    sep.lineWidth = 1
    sep.stroke()
  }

  drawText(row.label, in: NSRect(x: 88, y: ry + 20, width: 304, height: 30),
           font: fontUI(20, weight: .semibold), color: ink)
  drawText(row.name, in: NSRect(x: 88, y: ry + 54, width: 304, height: 24),
           font: fontMono(14, weight: .regular), color: muted)

  let tRect = NSRect(x: trackX, y: ry + 12, width: trackW, height: 84)
  fillRounded(tRect, radius: 10, fill: trackBg)

  if payload.piecewise {
    let kx = barOriginX + CGFloat(payload.kneePos) * barSpanW
    let kp = NSBezierPath()
    kp.move(to: NSPoint(x: kx, y: tRect.minY))
    kp.line(to: NSPoint(x: kx, y: tRect.maxY))
    kp.setLineDash([4, 4], count: 2, phase: 0)
    color(0x94A3B8, 0.30).setStroke()
    kp.lineWidth = 1.2
    kp.stroke()
  }

  let bFrac = scaleFrac(row.before_ms, frameMax: payload.frameMax, piecewise: payload.piecewise)
  let aFrac = scaleFrac(row.after_ms, frameMax: payload.frameMax, piecewise: payload.piecewise)
  let bW = max(8.0, CGFloat(bFrac) * barSpanW)
  let aW = max(8.0, CGFloat(aFrac) * barSpanW)

  let bBar = NSRect(x: barOriginX, y: ry + 24, width: bW, height: 24)
  fillRounded(bBar, radius: 5, fill: beforeCol)
  drawText(fmtMs(row.before_ms), in: NSRect(x: valColX, y: ry + 25, width: valColW, height: 22),
           font: fontMono(15, weight: .medium), color: color(0xCBD5E1), alignment: .right)

  let isRegr = row.status == "REGRESSION"
  let aBar = NSRect(x: barOriginX, y: ry + 58, width: aW, height: 24)
  fillRounded(aBar, radius: 5, fill: isRegr ? badCol : goodCol)
  drawText(fmtMs(row.after_ms), in: NSRect(x: valColX, y: ry + 59, width: valColW, height: 22),
           font: fontMono(15, weight: .bold), color: isRegr ? badInk : goodInk, alignment: .right)

  let spRect = NSRect(x: 1218, y: ry + 34, width: 166, height: 42)
  let (spBg, spFg, spTxt): (NSColor, NSColor, String) = {
    if isRegr { return (badBg, badInk, "\(fmtSpeedup(row.speedup)) REGR") }
    if row.status == "TARGET_MISS" { return (warnBg, warnInk, "\(fmtSpeedup(row.speedup)) MISS") }
    if row.speedup >= 1.2 { return (goodBg, goodInk, fmtSpeedup(row.speedup)) }
    return (color(0x94A3B8, 0.16), color(0xCBD5E1), fmtSpeedup(row.speedup))
  }()
  fillRounded(spRect, radius: 21, fill: spBg)
  drawText(spTxt, in: NSRect(x: spRect.minX + 8, y: spRect.minY + 9, width: spRect.width - 16, height: 26),
           font: fontMono(18, weight: .bold), color: spFg, alignment: .center)
}

let linePath = NSBezierPath()
linePath.move(to: NSPoint(x: deadlineX, y: chartTopY + 6))
linePath.line(to: NSPoint(x: deadlineX, y: chartTopY + CGFloat(min(4, payload.frameRows.count)) * rowH - 12))
badCol.setStroke()
linePath.lineWidth = 3.0
linePath.stroke()

let tagW: CGFloat = 178
let tagX = max(trackX, min(trackX + trackW - tagW, deadlineX - tagW / 2.0))
fillRounded(NSRect(x: tagX, y: 804, width: tagW, height: 28), radius: 8, fill: badBg, stroke: badCol, lineWidth: 1.2)
drawText("120Hz · 8.33 ms", in: NSRect(x: tagX, y: 808, width: tagW, height: 22),
         font: fontMono(14, weight: .bold), color: badInk, alignment: .center)

let rightCard = NSRect(x: 1444, y: 222, width: 700, height: 626)
fillRounded(rightCard, radius: 20, fill: cardBg, stroke: borderCol, lineWidth: 2)
drawText("冷启建代 · 热开重连 · 宿主税", in: NSRect(x: 1476, y: 246, width: 620, height: 38),
         font: fontUI(26, weight: .bold), color: ink)
drawText("同卷 APFS clonefile 与单键开销对比", in: NSRect(x: 1476, y: 286, width: 620, height: 24),
         font: fontUI(15, weight: .regular), color: muted)

for (idx, row) in payload.openRows.prefix(3).enumerated() {
  let by: CGFloat = 326 + CGFloat(idx) * 168
  if idx > 0 {
    let sep = NSBezierPath()
    sep.move(to: NSPoint(x: 1476, y: by - 10))
    sep.line(to: NSPoint(x: 2112, y: by - 10))
    color(0x94A3B8, 0.14).setStroke()
    sep.lineWidth = 1
    sep.stroke()
  }
  drawText(row.label, in: NSRect(x: 1476, y: by, width: 420, height: 28),
           font: fontUI(20, weight: .semibold), color: ink)
  drawText(row.name, in: NSRect(x: 1476, y: by + 30, width: 420, height: 20),
           font: fontMono(14, weight: .regular), color: muted)

  let isRegr = row.status == "REGRESSION"
  let spRect = NSRect(x: 1962, y: by + 4, width: 150, height: 38)
  fillRounded(spRect, radius: 19, fill: isRegr ? badBg : (row.speedup >= 1.2 ? goodBg : color(0x94A3B8, 0.16)))
  drawText(fmtSpeedup(row.speedup), in: NSRect(x: spRect.minX + 6, y: spRect.minY + 7, width: spRect.width - 12, height: 24),
           font: fontMono(18, weight: .bold), color: isRegr ? badInk : (row.speedup >= 1.2 ? goodInk : color(0xCBD5E1)), alignment: .center)

  let box = NSRect(x: 1476, y: by + 58, width: 636, height: 84)
  fillRounded(box, radius: 10, fill: trackBg)
  let localMax = max(row.before_ms, row.after_ms, 0.1) * 1.18
  let maxBarW: CGFloat = 460
  let bW = max(8.0, CGFloat(row.before_ms / localMax) * maxBarW)
  let aW = max(8.0, CGFloat(row.after_ms / localMax) * maxBarW)

  fillRounded(NSRect(x: 1490, y: by + 70, width: bW, height: 24), radius: 5, fill: beforeCol)
  drawText(fmtMs(row.before_ms), in: NSRect(x: 1490 + bW + 10, y: by + 71, width: 138, height: 22),
           font: fontMono(15, weight: .medium), color: color(0xCBD5E1))

  fillRounded(NSRect(x: 1490, y: by + 104, width: aW, height: 24), radius: 5, fill: isRegr ? badCol : goodCol)
  drawText(fmtMs(row.after_ms), in: NSRect(x: 1490 + aW + 10, y: by + 105, width: 138, height: 22),
           font: fontMono(15, weight: .bold), color: isRegr ? badInk : goodInk)
}

let bottomCard = NSRect(x: 56, y: 874, width: 2088, height: 422)
fillRounded(bottomCard, radius: 20, fill: cardBg, stroke: borderCol, lineWidth: 2)

if !payload.slices.isEmpty {
  drawText("切片收益归因（Per-Slice Attribution · 阈值 ≥ 1.20×）", in: NSRect(x: 88, y: 896, width: 1100, height: 34),
           font: fontUI(24, weight: .bold), color: ink)
  drawText("任何低于 1.20× 的负收益/微收益切片自动标记 DROP THIS SLICE 并阻止合入",
           in: NSRect(x: 1200, y: 902, width: 912, height: 24),
           font: fontUI(15, weight: .regular), color: muted, alignment: .right)

  let cols = 2
  let cellW: CGFloat = 1002
  let cellH: CGFloat = 78
  let gapX: CGFloat = 20
  let gapY: CGFloat = 12
  for (idx, s) in payload.slices.prefix(8).enumerated() {
    let c = idx % cols
    let r = idx / cols
    let sx = 88 + CGFloat(c) * (cellW + gapX)
    let sy = 944 + CGFloat(r) * (cellH + gapY)
    let drop = s.verdict == "DROP THIS SLICE"
    fillRounded(
      NSRect(x: sx, y: sy, width: cellW, height: cellH),
      radius: 12,
      fill: drop ? color(0x7F1D1D, 0.28) : cardInner,
      stroke: drop ? color(0xEF4444, 0.65) : borderCol,
      lineWidth: 1.5
    )
    drawText(s.name, in: NSRect(x: sx + 18, y: sy + 12, width: 610, height: 26),
             font: fontUI(19, weight: .bold), color: ink)
    let detail = "\(s.metric)   \(fmtMs(s.before_ms)) → \(fmtMs(s.after_ms))   +\(s.lines_added) / -\(s.lines_deleted) 行"
    drawText(detail, in: NSRect(x: sx + 18, y: sy + 44, width: 650, height: 22),
             font: fontMono(14, weight: .regular), color: muted)

    let tagRect = NSRect(x: sx + cellW - 296, y: sy + 18, width: 278, height: 42)
    fillRounded(tagRect, radius: 21, fill: drop ? badBg : goodBg)
    let tagTxt = drop ? "DROP THIS SLICE · \(fmtSpeedup(s.speedup))" : "KEEP · \(fmtSpeedup(s.speedup))"
    drawText(tagTxt, in: NSRect(x: tagRect.minX + 8, y: tagRect.minY + 10, width: tagRect.width - 16, height: 24),
             font: fontMono(16, weight: .bold), color: drop ? badInk : goodInk, alignment: .center)
  }
} else {
  drawText("全量 15 项指标审计总览（Before → After）", in: NSRect(x: 88, y: 896, width: 1000, height: 34),
           font: fontUI(24, weight: .bold), color: ink)
  let cols = 3
  let cellW: CGFloat = 660
  let cellH: CGFloat = 62
  let gapX: CGFloat = 22
  let gapY: CGFloat = 10
  for (idx, m) in payload.allMetrics.prefix(15).enumerated() {
    let c = idx % cols
    let r = idx / cols
    let mx = 88 + CGFloat(c) * (cellW + gapX)
    let my = 942 + CGFloat(r) * (cellH + gapY)
    let isRegr = m.status == "REGRESSION"
    fillRounded(
      NSRect(x: mx, y: my, width: cellW, height: cellH),
      radius: 10,
      fill: isRegr ? color(0x7F1D1D, 0.25) : cardInner,
      stroke: isRegr ? color(0xEF4444, 0.55) : borderCol,
      lineWidth: 1.2
    )
    drawText(m.label, in: NSRect(x: mx + 14, y: my + 8, width: 260, height: 24),
             font: fontUI(16, weight: .semibold), color: ink)
    drawText(m.name, in: NSRect(x: mx + 14, y: my + 34, width: 260, height: 18),
             font: fontMono(12, weight: .regular), color: muted)
    let valStr = "\(fmtMs(m.before_ms)) → \(fmtMs(m.after_ms))"
    drawText(valStr, in: NSRect(x: mx + 280, y: my + 20, width: 244, height: 22),
             font: fontMono(15, weight: .medium), color: color(0xE2E8F0), alignment: .right)
    let spRect = NSRect(x: mx + cellW - 122, y: my + 14, width: 108, height: 34)
    fillRounded(spRect, radius: 17, fill: isRegr ? badBg : (m.speedup >= 1.2 ? goodBg : color(0x94A3B8, 0.16)))
    drawText(fmtSpeedup(m.speedup), in: NSRect(x: spRect.minX + 4, y: spRect.minY + 7, width: spRect.width - 8, height: 22),
             font: fontMono(15, weight: .bold), color: isRegr ? badInk : (m.speedup >= 1.2 ? goodInk : color(0xCBD5E1)), alignment: .center)
  }
}

drawText(payload.footerLeft, in: NSRect(x: 68, y: 1322, width: 1180, height: 30),
         font: fontMono(16, weight: .regular), color: muted)
drawText(payload.footerRight, in: NSRect(x: 1260, y: 1322, width: 872, height: 30),
         font: fontMono(16, weight: .regular), color: muted, alignment: .right)

NSGraphicsContext.restoreGraphicsState()

guard let pngData = rep.representation(using: .png, properties: [:]) else {
  fputs("failed to encode png\n", stderr)
  exit(1)
}
try pngData.write(to: URL(fileURLWithPath: args[2]))
"""


def resolve_repo_path(raw: str) -> Path:
    path = Path(raw)
    return path if path.is_absolute() else (REPO_ROOT / path).resolve()


def git_head_sha() -> str:
    result = subprocess.run(
        ["git", "-C", str(REPO_ROOT), "rev-parse", "--short=12", "HEAD"],
        capture_output=True,
        text=True,
        check=False,
    )
    return result.stdout.strip() if result.returncode == 0 else "unknown"


def collect_host_info() -> dict[str, Any]:
    cpu = "unknown"
    res = subprocess.run(
        ["sysctl", "-n", "machdep.cpu.brand_string"],
        capture_output=True,
        text=True,
        check=False,
    )
    if res.returncode == 0 and res.stdout.strip():
        cpu = res.stdout.strip()
    cores = os.cpu_count() or 1
    try:
        load_1m = round(os.getloadavg()[0], 2)
    except OSError:
        load_1m = 0.0
    return {"cpu": cpu, "cores": cores, "load_1m": load_1m}


def compile_render_binary() -> Path:
    PERF_WORK_DIR.mkdir(parents=True, exist_ok=True)
    digest = hashlib.sha256(SWIFT_RENDER_SOURCE.encode("utf-8")).hexdigest()[:16]
    binary = PERF_WORK_DIR / f"render-board-{digest}"
    if binary.is_file() and os.access(binary, os.X_OK):
        return binary

    with tempfile.TemporaryDirectory(prefix="render-build-", dir=str(PERF_WORK_DIR)) as tmp:
        src = Path(tmp) / "render.swift"
        out = Path(tmp) / "render-board"
        src.write_text(SWIFT_RENDER_SOURCE, encoding="utf-8")
        subprocess.run(
            [
                "xcrun",
                "swiftc",
                "-O",
                str(src),
                "-o",
                str(out),
                "-framework",
                "AppKit",
                "-framework",
                "CoreGraphics",
                "-framework",
                "Foundation",
            ],
            check=True,
        )
        os.replace(out, binary)
    return binary


def render_png(
    baseline: dict[str, Any],
    candidate: dict[str, Any],
    evaluation: dict[str, Any],
    out_png: Path,
) -> None:
    metrics = evaluation["metrics"]
    frame_rows = [metrics[k] for k in FRAME_CHART_METRICS if k in metrics]
    open_rows = [metrics[k] for k in OPEN_CHART_METRICS if k in metrics]
    frame_max = max(
        [FRAME_BUDGET_MS]
        + [max(r["before_ms"], r["after_ms"]) for r in frame_rows]
    )
    budget_pos, piecewise = scale_fraction(FRAME_BUDGET_MS, frame_max)
    knee_pos, _ = scale_fraction(16.67, frame_max)
    best_speedup = max((m["speedup"] for m in metrics.values()), default=1.0)
    below_120hz = sum(1 for r in frame_rows if r["after_ms"] <= FRAME_BUDGET_MS)

    passed = evaluation["passed"]
    inv = evaluation["invariants"]
    reg_count = len(evaluation["regressions"])
    host = candidate.get("host") or baseline.get("host") or {}
    samples = candidate.get("samples") or baseline.get("samples") or {}
    short_preview = " · ".join((samples.get("short") or [])[:4])

    payload = {
        "passed": passed,
        "verdictTitle": "PASS · 可合入" if passed else "REJECT · 含负收益或破不变量",
        "headline": (
            f"峰值提速 {fmt_speedup(best_speedup)} · {below_120hz}/{len(frame_rows)} 项进入 120Hz"
            if passed
            else "; ".join(evaluation["reasons"][:2])
        ),
        "subtitle": (
            f"Owltype Zero-Stall Perf Board  |  "
            f"{baseline.get('label', 'baseline')} ({str(baseline.get('git_sha', ''))[:10]}) -> "
            f"{candidate.get('label', 'candidate')} ({str(candidate.get('git_sha', ''))[:10]})"
        ),
        "footerLeft": (
            f"Host: {host.get('cpu', 'unknown')} ({host.get('cores', '?')}c, load {host.get('load_1m', '?')})  |  "
            f"rounds={candidate.get('rounds', '?')}  |  "
            f"errors: base={evaluation['errors']['baseline']} cand={evaluation['errors']['candidate']}"
        ),
        "footerRight": (
            f"{candidate.get('timestamp', '')}"
            + (f"  |  样本: {short_preview}" if short_preview else "")
        ),
        "axisNote": (
            f"分段线性刻度：0–16.67 ms 占 45%（120Hz 红线 8.33 ms），16.67–{frame_max * 1.08:.0f} ms 占 55%"
            if piecewise
            else f"线性刻度：0–{max(12.0, frame_max * 1.12):.1f} ms（120Hz 红线 = 8.33 ms）"
        ),
        "frameMax": frame_max,
        "budgetPos": budget_pos,
        "piecewise": piecewise,
        "kneePos": knee_pos,
        "pills": [
            {"label": "pinyin-parity", "ok": inv["pinyin_parity"]},
            {"label": "model-parity", "ok": inv["model_parity"]},
            {"label": "learning", "ok": inv["learning"]},
            {
                "label": "0 regressions" if reg_count == 0 else f"{reg_count} regressions",
                "ok": inv["zero_regressions"],
            },
        ],
        "frameRows": frame_rows,
        "openRows": open_rows,
        "slices": evaluation["slices"],
        "allMetrics": [metrics[k] for k in METRIC_KEYS if k in metrics],
    }

    binary = compile_render_binary()
    out_png.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="render-run-", dir=str(PERF_WORK_DIR)) as tmp:
        payload_path = Path(tmp) / "payload.json"
        payload_path.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")
        subprocess.run([str(binary), str(payload_path), str(out_png)], check=True)


def measure_xctest_host_tax_ms() -> dict[str, Any]:
    proc = subprocess.run(
        [
            sys.executable,
            str(REPO_ROOT / "scripts" / "verify.py"),
            "swift",
            "--test",
            "HotPathLatencyTests/testWave3HostHotPathSubtractionStaysUnderFiftyMicroseconds",
        ],
        cwd=str(REPO_ROOT),
        capture_output=True,
        text=True,
        check=True,
    )
    combined = proc.stdout + "\n" + proc.stderr
    match = re.search(
        r"WAVE3_REAL_HOST_TAX_MS\s+median=([0-9.]+)\s+min=([0-9.]+)\s+max=([0-9.]+)",
        combined,
    )
    if not match:
        raise RuntimeError(
            "HotPathLatencyTests did not emit WAVE3_REAL_HOST_TAX_MS line"
        )
    med, lo, hi = (float(match.group(1)), float(match.group(2)), float(match.group(3)))
    return {
        "median": round(med, 4),
        "min": round(lo, 4),
        "max": round(hi, 4),
        "runs": [round(lo, 4), round(med, 4), round(hi, 4)],
    }


def cmd_measure(args: argparse.Namespace) -> int:
    if args.rounds < 1:
        raise SystemExit("--rounds must be >= 1")

    resources = resolve_repo_path(args.resources)
    lib_path = resolve_repo_path(args.lib)
    header_path = resolve_repo_path(args.header)
    kb_model = resources / "models" / "keyboard-model.bin"
    settled_model = resources / "models" / "settled-model.bin"

    for required in (resources, lib_path, header_path, kb_model, settled_model):
        if not required.exists():
            raise SystemExit(f"missing required input: {required}")

    kb_sha = file_sha256(kb_model)
    settled_sha = file_sha256(settled_model)

    # Keep temporary staging under repo build/perf-work so clonefile runs on the same APFS volume as resources.
    PERF_WORK_DIR.mkdir(parents=True, exist_ok=True)
    tmp_dir = Path(tempfile.mkdtemp(prefix="measure-", dir=str(PERF_WORK_DIR)))
    try:
        src_path = tmp_dir / "bench.swift"
        bin_path = tmp_dir / "bench"
        cfg_path = tmp_dir / "config.json"
        work_dir = tmp_dir / "runs"
        work_dir.mkdir(parents=True, exist_ok=True)

        src_path.write_text(SWIFT_MEASURE_SOURCE, encoding="utf-8")
        subprocess.run(
            [
                "xcrun",
                "swiftc",
                "-O",
                "-import-objc-header",
                str(header_path),
                str(src_path),
                str(lib_path),
                "-o",
                str(bin_path),
                "-framework",
                "Accelerate",
                "-framework",
                "AppKit",
                "-framework",
                "Foundation",
                "-framework",
                "Security",
                "-lsqlite3",
                "-liconv",
            ],
            check=True,
        )

        cfg_path.write_text(
            json.dumps(
                {
                    "resources": str(resources),
                    "workDir": str(work_dir),
                    "rounds": args.rounds,
                    "keyboardModelPath": str(kb_model),
                    "keyboardModelSha256": kb_sha,
                    "settledModelPath": str(settled_model),
                    "settledModelSha256": settled_sha,
                    "corpusShort": list(CORPUS_SHORT),
                    "corpusLong": list(CORPUS_LONG),
                },
                ensure_ascii=False,
            ),
            encoding="utf-8",
        )

        proc = subprocess.run(
            [str(bin_path), str(cfg_path)],
            capture_output=True,
            text=True,
            check=True,
        )
        if proc.stderr.strip():
            sys.stderr.write(proc.stderr)
        raw = json.loads(proc.stdout)
    finally:
        shutil.rmtree(tmp_dir, ignore_errors=True)

    runs_map: dict[str, list[float]] = raw.get("runs", {})
    metrics: dict[str, Any] = {}
    errors = int(raw.get("errors", 0))
    for key in METRIC_KEYS:
        vals = runs_map.get(key) or []
        if not vals:
            errors += 1
            metrics[key] = {"median": 0.0, "min": 0.0, "max": 0.0, "runs": []}
        else:
            metrics[key] = summarize_runs(vals)

    host_tax_source = "standalone_ffi_probe"
    if args.host_tax_xctest:
        metrics["host_tax_ms"] = measure_xctest_host_tax_ms()
        host_tax_source = "xctest_owltype_module"

    if args.extra_metrics:
        extra_path = resolve_repo_path(args.extra_metrics)
        extra_doc = json.loads(extra_path.read_text(encoding="utf-8"))
        merge_extra_metrics(metrics, extra_doc)
        extra_payload = extra_doc.get("metrics") if isinstance(extra_doc.get("metrics"), dict) else extra_doc
        if isinstance(extra_payload, dict) and "host_tax_ms" in extra_payload:
            host_tax_source = str(extra_doc.get("host_tax_source") or "extra_metrics")

    samples = raw.get("samples", {"short": [], "long": []})
    if not samples.get("short") or not samples.get("long"):
        errors += 1

    document = {
        "schema_version": SCHEMA_VERSION,
        "label": args.label,
        "git_sha": git_head_sha(),
        "timestamp": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "host": collect_host_info(),
        "host_tax_source": host_tax_source,
        "rounds": args.rounds,
        "errors": errors,
        "samples": samples,
        "metrics": metrics,
    }

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(document, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    print(
        f"measured label={args.label} rounds={args.rounds} errors={errors} "
        f"cold={metrics['cold_stage_open_ms']['median']:.2f}ms "
        f"warm={metrics['warm_gen_open_ms']['median']:.2f}ms "
        f"kb_warm_p95={metrics['kb_model_warm_p95_ms']['median']:.2f}ms "
        f"settled_p95={metrics['settled_model_p95_ms']['median']:.2f}ms "
        f"out={out_path}"
    )
    if errors > 0:
        sys.stderr.write(f"measurement recorded {errors} error(s)\n")
        return 1
    return 0


def cmd_compare(args: argparse.Namespace) -> int:
    baseline = json.loads(Path(args.baseline).read_text(encoding="utf-8"))
    candidate = json.loads(Path(args.candidate).read_text(encoding="utf-8"))
    slices = (
        json.loads(Path(args.slices).read_text(encoding="utf-8"))
        if args.slices
        else None
    )

    evaluation = evaluate_verdict(
        baseline=baseline,
        candidate=candidate,
        target_metrics=args.target_metric or [],
        min_speedup=args.min_speedup,
        parity_ok=args.parity_ok,
        learning_ok=args.learning_ok,
        slices=slices,
    )

    html_path = Path(args.html)
    html_path.parent.mkdir(parents=True, exist_ok=True)
    html_path.write_text(render_html(baseline, candidate, evaluation), encoding="utf-8")

    if args.png:
        render_png(baseline, candidate, evaluation, Path(args.png))

    summary = f"verdict={evaluation['verdict']} regressions={len(evaluation['regressions'])} html={html_path}"
    if args.png:
        summary += f" png={args.png}"
    print(summary)
    for reason in evaluation["reasons"]:
        sys.stderr.write(f"REJECT REASON: {reason}\n")
    return 0 if evaluation["passed"] else 1


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Owltype zero-stall typing benchmark & 3-second acceptance board."
    )
    sub = parser.add_subparsers(dest="command", required=True)

    m = sub.add_parser("measure", help="Run FFI + model + host-tax benchmarks and emit JSON.")
    m.add_argument("--out", required=True, help="Output measurement JSON path.")
    m.add_argument("--label", default="run", help="Run label (e.g. baseline, wave1).")
    m.add_argument("--rounds", type=int, default=5, help="Number of rounds (default: 5).")
    m.add_argument("--resources", default="data/owl-rime/msime", help="MSIME resources directory.")
    m.add_argument("--lib", default="lib/libowl_msime_ffi.a", help="Static Rust FFI library.")
    m.add_argument("--header", default="include/owl_msime_ffi.h", help="C FFI header.")
    m.add_argument("--extra-metrics", default=None, help="Optional JSON file overriding/adding metrics.")
    m.add_argument(
        "--host-tax-xctest",
        action="store_true",
        help="Measure host_tax_ms via real Owltype HotPathLatencyTests XCTest instead of standalone FFI probe.",
    )
    m.set_defaults(func=cmd_measure)

    c = sub.add_parser("compare", help="Compare baseline vs candidate JSON and render acceptance board.")
    c.add_argument("--baseline", required=True, help="Baseline measurement JSON.")
    c.add_argument("--candidate", required=True, help="Candidate measurement JSON.")
    c.add_argument("--html", required=True, help="Output self-contained HTML board.")
    c.add_argument("--png", default=None, help="Optional output 2200x1400 Retina PNG path.")
    c.add_argument("--slices", default=None, help="Optional per-slice attribution JSON.")
    c.add_argument(
        "--target-metric",
        action="extend",
        nargs="+",
        default=[],
        help="Target metric(s) required to beat --min-speedup.",
    )
    c.add_argument("--min-speedup", type=float, default=1.2, help="Minimum required target speedup (default: 1.2).")
    c.add_argument("--parity-ok", action="store_true", help="Confirm pinyin & model parity verified.")
    c.add_argument("--learning-ok", action="store_true", help="Confirm user learning verified.")
    c.set_defaults(func=cmd_compare)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    raise SystemExit(main())
