#!/usr/bin/env python3
from __future__ import annotations

import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT_PATH = Path(__file__).resolve().parent / "perf-acceptance-board.py"


def load_board_module():
    spec = importlib.util.spec_from_file_location("perf_acceptance_board", SCRIPT_PATH)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


BOARD = load_board_module()


def make_measurement(
    label: str,
    overrides: dict[str, tuple[float, float, float]] | None = None,
    errors: int = 0,
) -> dict:
    defaults: dict[str, tuple[float, float, float]] = {
        "cold_stage_open_ms": (240.0, 220.0, 260.0),
        "warm_gen_open_ms": (38.0, 35.0, 42.0),
        "short_cold_p50_ms": (0.8, 0.7, 0.9),
        "short_cold_p95_ms": (1.6, 1.4, 1.8),
        "short_cold_p99_ms": (2.5, 2.2, 2.8),
        "long_cold_p50_ms": (1.8, 1.6, 2.0),
        "long_cold_p95_ms": (4.5, 4.1, 4.9),
        "long_cold_p99_ms": (11.2, 10.4, 12.0),
        "kb_model_cold_p50_ms": (6.4, 6.0, 6.8),
        "kb_model_cold_p95_ms": (14.5, 13.8, 15.2),
        "kb_model_warm_p95_ms": (18.4, 17.5, 19.2),
        "kb_model_warm_p99_ms": (22.0, 20.8, 23.1),
        "settled_model_p50_ms": (42.0, 39.0, 45.0),
        "settled_model_p95_ms": (68.0, 64.0, 72.0),
        "host_tax_ms": (1.9, 1.7, 2.1),
    }
    if overrides:
        defaults.update(overrides)
    metrics = {
        key: {
            "median": med,
            "min": lo,
            "max": hi,
            "runs": [lo, med, hi],
        }
        for key, (med, lo, hi) in defaults.items()
    }
    return {
        "schema_version": 1,
        "label": label,
        "git_sha": "deadbeef1234",
        "timestamp": "2026-12-10T00:00:00Z",
        "host": {"cpu": "Apple Silicon Test", "cores": 12, "load_1m": 1.25},
        "rounds": 3,
        "errors": errors,
        "samples": {
            "short": ["你好吗", "我很好", "早上好", "晚上好", "明天见"],
            "long": ["我想知道怎么把能提高", "今天天气真好我们去公园"],
        },
        "metrics": metrics,
    }


class EvaluateVerdictTests(unittest.TestCase):
    def test_clean_pass_with_10x_speedup(self) -> None:
        base = make_measurement("baseline")
        cand = make_measurement(
            "candidate",
            overrides={
                "cold_stage_open_ms": (20.0, 18.0, 22.0),
                "warm_gen_open_ms": (3.2, 3.0, 3.5),
                "kb_model_warm_p95_ms": (1.8, 1.6, 2.0),
                "kb_model_warm_p99_ms": (2.1, 1.9, 2.3),
                "settled_model_p95_ms": (6.4, 6.0, 6.8),
                "long_cold_p99_ms": (3.1, 2.9, 3.3),
                "host_tax_ms": (0.18, 0.16, 0.20),
            },
        )
        slices = [
            {
                "name": "APFS read-only mmap",
                "metric": "cold_stage_open_ms",
                "before_ms": 240.0,
                "after_ms": 20.0,
                "lines_added": 120,
                "lines_deleted": 84,
            },
            {
                "name": "Accelerate BLAS rerank",
                "metric": "kb_model_warm_p95_ms",
                "before_ms": 18.4,
                "after_ms": 1.8,
                "lines_added": 95,
                "lines_deleted": 31,
            },
        ]
        ev = BOARD.evaluate_verdict(
            baseline=base,
            candidate=cand,
            target_metrics=["cold_stage_open_ms", "kb_model_warm_p95_ms"],
            min_speedup=1.2,
            parity_ok=True,
            learning_ok=True,
            slices=slices,
        )
        self.assertTrue(ev["passed"], ev["reasons"])
        self.assertEqual(ev["verdict"], "PASS")
        self.assertEqual(ev["regressions"], [])
        self.assertGreaterEqual(ev["metrics"]["cold_stage_open_ms"]["speedup"], 10.0)
        self.assertEqual([s["verdict"] for s in ev["slices"]], ["KEEP", "KEEP"])

    def test_reject_target_speedup_below_threshold(self) -> None:
        base = make_measurement("baseline")
        cand = make_measurement(
            "candidate",
            overrides={"cold_stage_open_ms": (215.0, 200.0, 230.0)},
        )
        ev = BOARD.evaluate_verdict(
            baseline=base,
            candidate=cand,
            target_metrics=["cold_stage_open_ms"],
            min_speedup=1.2,
            parity_ok=True,
            learning_ok=True,
        )
        self.assertFalse(ev["passed"])
        self.assertEqual(ev["verdict"], "REJECT")
        self.assertEqual(ev["metrics"]["cold_stage_open_ms"]["status"], "TARGET_MISS")
        self.assertTrue(any("speedup" in r for r in ev["reasons"]))

    def test_reject_non_target_metric_regression(self) -> None:
        base = make_measurement("baseline")
        cand = make_measurement(
            "candidate",
            overrides={
                "cold_stage_open_ms": (18.0, 16.0, 20.0),
                "short_cold_p99_ms": (4.5, 4.1, 4.9),
            },
        )
        ev = BOARD.evaluate_verdict(
            baseline=base,
            candidate=cand,
            target_metrics=["cold_stage_open_ms"],
            min_speedup=1.2,
            parity_ok=True,
            learning_ok=True,
        )
        self.assertFalse(ev["passed"])
        self.assertEqual(ev["verdict"], "REJECT")
        self.assertIn("short_cold_p99_ms", ev["regressions"])
        self.assertEqual(ev["metrics"]["short_cold_p99_ms"]["status"], "REGRESSION")
        self.assertFalse(ev["invariants"]["zero_regressions"])

    def test_reject_when_errors_nonzero(self) -> None:
        base = make_measurement("baseline")
        cand_err = make_measurement("candidate", overrides={"cold_stage_open_ms": (15.0, 14.0, 16.0)}, errors=1)
        ev_cand = BOARD.evaluate_verdict(
            baseline=base,
            candidate=cand_err,
            target_metrics=["cold_stage_open_ms"],
            parity_ok=True,
            learning_ok=True,
        )
        self.assertFalse(ev_cand["passed"])
        self.assertTrue(any("candidate errors=1" in r for r in ev_cand["reasons"]))

        base_err = make_measurement("baseline", errors=2)
        cand_ok = make_measurement("candidate", overrides={"cold_stage_open_ms": (15.0, 14.0, 16.0)})
        ev_base = BOARD.evaluate_verdict(
            baseline=base_err,
            candidate=cand_ok,
            target_metrics=["cold_stage_open_ms"],
            parity_ok=True,
            learning_ok=True,
        )
        self.assertFalse(ev_base["passed"])
        self.assertTrue(any("baseline errors=2" in r for r in ev_base["reasons"]))

    def test_reject_when_parity_or_learning_unverified(self) -> None:
        base = make_measurement("baseline")
        cand = make_measurement("candidate", overrides={"cold_stage_open_ms": (20.0, 18.0, 22.0)})

        ev_no_parity = BOARD.evaluate_verdict(
            baseline=base,
            candidate=cand,
            target_metrics=["cold_stage_open_ms"],
            parity_ok=False,
            learning_ok=True,
        )
        self.assertFalse(ev_no_parity["passed"])
        self.assertFalse(ev_no_parity["invariants"]["pinyin_parity"])
        self.assertFalse(ev_no_parity["invariants"]["model_parity"])

        ev_no_learning = BOARD.evaluate_verdict(
            baseline=base,
            candidate=cand,
            target_metrics=["cold_stage_open_ms"],
            parity_ok=True,
            learning_ok=False,
        )
        self.assertFalse(ev_no_learning["passed"])
        self.assertFalse(ev_no_learning["invariants"]["learning"])

    def test_reject_slice_below_1_2x_marked_drop(self) -> None:
        base = make_measurement("baseline")
        cand = make_measurement("candidate", overrides={"cold_stage_open_ms": (20.0, 18.0, 22.0)})
        slices = [
            {
                "name": "Good APFS mmap",
                "metric": "cold_stage_open_ms",
                "before_ms": 240.0,
                "after_ms": 20.0,
                "lines_added": 100,
                "lines_deleted": 60,
            },
            {
                "name": "Speculative micro-cache",
                "metric": "short_cold_p50_ms",
                "before_ms": 0.80,
                "after_ms": 0.74,
                "lines_added": 190,
                "lines_deleted": 12,
            },
        ]
        ev = BOARD.evaluate_verdict(
            baseline=base,
            candidate=cand,
            target_metrics=["cold_stage_open_ms"],
            parity_ok=True,
            learning_ok=True,
            slices=slices,
        )
        self.assertFalse(ev["passed"])
        self.assertEqual(ev["verdict"], "REJECT")
        self.assertEqual(ev["slices"][0]["verdict"], "KEEP")
        self.assertEqual(ev["slices"][1]["verdict"], "DROP THIS SLICE")
        self.assertTrue(any("DROP THIS SLICE" in r for r in ev["reasons"]))

    def test_small_jitter_within_regression_tolerance_passes(self) -> None:
        base = make_measurement("baseline")
        cand = make_measurement(
            "candidate",
            overrides={
                "cold_stage_open_ms": (20.0, 18.0, 22.0),
                "short_cold_p50_ms": (1.02, 0.95, 1.08),
            },
        )
        ev = BOARD.evaluate_verdict(
            baseline=base,
            candidate=cand,
            target_metrics=["cold_stage_open_ms"],
            parity_ok=True,
            learning_ok=True,
        )
        self.assertTrue(ev["passed"], ev["reasons"])


class CompareEndToEndTests(unittest.TestCase):
    def test_compare_emits_html_and_retina_png_for_pass_and_reject(self) -> None:
        base = make_measurement("baseline-main")
        cand_pass = make_measurement(
            "wave3-zero-stall",
            overrides={
                "cold_stage_open_ms": (14.2, 13.5, 15.0),
                "warm_gen_open_ms": (2.4, 2.2, 2.6),
                "short_cold_p99_ms": (1.1, 1.0, 1.2),
                "long_cold_p99_ms": (3.2, 3.0, 3.4),
                "kb_model_warm_p95_ms": (2.1, 1.9, 2.3),
                "kb_model_warm_p99_ms": (2.6, 2.4, 2.8),
                "settled_model_p95_ms": (7.4, 7.0, 7.8),
                "host_tax_ms": (0.14, 0.12, 0.16),
            },
        )
        slices_pass = [
            {
                "name": "Wave 1 · 只读 mmap 词典 + 异步学习解耦",
                "metric": "cold_stage_open_ms",
                "before_ms": 240.0,
                "after_ms": 14.2,
                "lines_added": 210,
                "lines_deleted": 165,
            },
            {
                "name": "Wave 2 · Accelerate BLAS 神经重排",
                "metric": "kb_model_warm_p95_ms",
                "before_ms": 18.4,
                "after_ms": 2.1,
                "lines_added": 148,
                "lines_deleted": 42,
            },
            {
                "name": "Wave 3 · Swift 热路径去 FFI/Font 税",
                "metric": "host_tax_ms",
                "before_ms": 1.9,
                "after_ms": 0.14,
                "lines_added": 76,
                "lines_deleted": 54,
            },
        ]
        slices_reject = slices_pass + [
            {
                "name": "Wave X · 负收益投机缓存",
                "metric": "short_cold_p50_ms",
                "before_ms": 0.80,
                "after_ms": 0.78,
                "lines_added": 180,
                "lines_deleted": 5,
            }
        ]

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            base_json = root / "base.json"
            cand_json = root / "cand.json"
            slices_ok_json = root / "slices-ok.json"
            slices_bad_json = root / "slices-bad.json"
            html_ok = root / "board-ok.html"
            png_ok = root / "board-ok.png"
            html_bad = root / "board-bad.html"
            png_bad = root / "board-bad.png"

            base_json.write_text(json.dumps(base), encoding="utf-8")
            cand_json.write_text(json.dumps(cand_pass), encoding="utf-8")
            slices_ok_json.write_text(json.dumps(slices_pass, ensure_ascii=False), encoding="utf-8")
            slices_bad_json.write_text(json.dumps(slices_reject, ensure_ascii=False), encoding="utf-8")

            proc_ok = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT_PATH),
                    "compare",
                    "--baseline",
                    str(base_json),
                    "--candidate",
                    str(cand_json),
                    "--html",
                    str(html_ok),
                    "--png",
                    str(png_ok),
                    "--slices",
                    str(slices_ok_json),
                    "--target-metric",
                    "cold_stage_open_ms",
                    "kb_model_warm_p95_ms",
                    "--parity-ok",
                    "--learning-ok",
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc_ok.returncode, 0, proc_ok.stderr)
            html_text = html_ok.read_text(encoding="utf-8")
            for token in (
                "PASS · 可合入",
                "8.33 ms",
                "pinyin-parity",
                "model-parity",
                "learning",
                "0 regressions",
                "@keyframes",
                "kb_model_warm_p95_ms",
                "Wave 1",
            ):
                self.assertIn(token, html_text)

            png_bytes = png_ok.read_bytes()
            self.assertTrue(png_bytes.startswith(b"\x89PNG\r\n\x1a\n"))
            self.assertGreater(len(png_bytes), 10_240)

            proc_bad = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT_PATH),
                    "compare",
                    "--baseline",
                    str(base_json),
                    "--candidate",
                    str(cand_json),
                    "--html",
                    str(html_bad),
                    "--png",
                    str(png_bad),
                    "--slices",
                    str(slices_bad_json),
                    "--target-metric",
                    "cold_stage_open_ms",
                    "--parity-ok",
                    "--learning-ok",
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc_bad.returncode, 1)
            bad_html = html_bad.read_text(encoding="utf-8")
            self.assertIn("REJECT · 含负收益或破不变量", bad_html)
            self.assertIn("DROP THIS SLICE", bad_html)
            bad_png = png_bad.read_bytes()
            self.assertTrue(bad_png.startswith(b"\x89PNG\r\n\x1a\n"))
            self.assertGreater(len(bad_png), 10_240)

    def test_reject_host_tax_provenance_mismatch_or_probe_target(self) -> None:
        base = make_measurement("baseline")
        cand = make_measurement("candidate", overrides={"host_tax_ms": (0.001, 0.0008, 0.0012)})
        base["host_tax_source"] = "standalone_ffi_probe"
        cand["host_tax_source"] = "xctest_owltype_module"
        ev_mismatch = BOARD.evaluate_verdict(
            baseline=base,
            candidate=cand,
            target_metrics=["host_tax_ms"],
            parity_ok=True,
            learning_ok=True,
        )
        self.assertFalse(ev_mismatch["passed"])
        self.assertTrue(any("provenance mismatch" in r for r in ev_mismatch["reasons"]))

        cand["host_tax_source"] = "standalone_ffi_probe"
        ev_probe = BOARD.evaluate_verdict(
            baseline=base,
            candidate=cand,
            target_metrics=["host_tax_ms"],
            parity_ok=True,
            learning_ok=True,
        )
        self.assertFalse(ev_probe["passed"])
        self.assertTrue(any("standalone_ffi_probe" in r for r in ev_probe["reasons"]))


if __name__ == "__main__":
    unittest.main()
