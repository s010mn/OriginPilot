import ast
import json
import tempfile
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

ASSETS = Path(__file__).resolve().parents[1] / "assets"
SOURCE = "\n".join((ASSETS / f).read_text(encoding="utf-8") for f in ("legacy.py", "intervals.py", "figures.py", "runner.py"))
SCOPE = {"__MODULES__": [], "__JOB_JSON__": ""}
exec(compile(SOURCE.rsplit("\n_main()", 1)[0], "wrapper.py", "exec"), SCOPE)


class EngineTests(unittest.TestCase):
    def route(self, version, engine="auto", modern=True):
        self.rec = {}
        po = SimpleNamespace(LT_get_var=lambda _: version, LT_execute=None, Save=None,
                             PGTYPE_WKS=2, PGTYPE_GRAPH=3)
        op = SimpleNamespace(**{key: lambda: None for key in
                               "new open pages new_book new_graph save find_graph lt_exec lt_float".split()})
        with patch.dict(sys.modules, {"PyOrigin": po, "originpro": op if modern else None}):
            selected = SCOPE["_backend"](engine, self.rec)
        self.assertEqual(selected is op, self.rec["engine"] == "originpro")
        return self.rec["engine"]

    def test_python37_grammar(self):
        for source in (SOURCE, *((ASSETS / name).read_text(encoding="utf-8") for name in ("plot.py", "calibrate.py", "revise.py","operations.py","compose.py","peaks.py"))):
            ast.parse(source, feature_version=(3, 7))

    def test_versions_and_b_releases(self):
        for version in (9.7, 9.75):
            self.assertEqual(self.route(version), "pyorigin")
            self.assertEqual(self.rec["compatibility"], "unverified")
        for version in (9.8, 9.85, 9.9, 9.95, 10.0, 10.05, 10.1, 10.15, 10.2, 10.25, 10.3, 10.35, 10.400137, 10.5):
            with self.subTest(version=version):
                self.assertEqual(self.route(version), "originpro")
                self.assertEqual(self.rec["compatibility"] == "tested-family", version == 10.400137)
                self.assertEqual(self.route(version, modern=False), "pyorigin")
                self.assertEqual(self.route(version, "pyorigin"), "pyorigin")

    def test_no_silent_switch_for_explicit_engine(self):
        with self.assertRaises(ImportError):
            self.route(10.4, "originpro", modern=False)
        self.assertEqual(self.rec["error_code"], "engine_unavailable")
        for bad in (9.69, 0, float("nan")):
            with self.assertRaises(RuntimeError):
                self.route(bad)
            self.assertEqual(self.rec["error_code"], "unsupported_origin")

    def test_fail_closed_on_preexisting_pid(self):
        rec = {}
        SCOPE["_render"](dict(run_id="a", script_file="", out_dir="", base_name="a",
                              desktop_pids=[SCOPE["os"].getpid()]), rec, True)
        self.assertEqual(rec["error_code"], "desktop_refused")
        self.assertNotIn("private_instance", rec)

    def test_origin_ownership_before_fallible_source_read(self):
        with tempfile.TemporaryDirectory() as folder:
            receipt = Path(folder) / "_rcpt_local.json"
            job = dict(run_id="local", script_file="", out_dir=folder, base_name="a",
                       desktop_pids=[], receipt_path=str(receipt), source_file=str(Path(folder) / "missing.py"))
            with self.assertRaises(FileNotFoundError):
                SCOPE["_render"](job, {}, False)
            self.assertFalse(receipt.exists())
            owner = json.loads(receipt.with_suffix(".owner").read_text(encoding="utf-8"))
            self.assertEqual(owner, dict(run_id="local", pid=SCOPE["os"].getpid(),
                                         private_instance=True, phase="prepare"))

    def test_legacy_open_only_allows_readonly(self):
        self.route(9.7)
        calls = []
        with patch.dict(sys.modules, {"PyOrigin": SimpleNamespace(
                LT_execute=lambda text: None, LT_get_var=None, Save=None, PGTYPE_WKS=2,
                PGTYPE_GRAPH=3, Load=lambda *args: calls.append(args) or False)}):
            op = SCOPE["_LegacyOrigin"]()
            with self.assertRaises(ValueError):
                op.open("demo.opju", readonly=False)
            self.assertFalse(op.open("demo.opju", readonly=True))
        self.assertEqual(calls, [("demo.opju", True)])

    def test_pub_text_wraps_only_cjk_runs_and_preserves_escapes(self):
        pub_text = SCOPE["_pub_text"]
        cases = [
            ("Concentration (mg/L)", "Concentration (mg/L)"),
            ("压力 (MPa) Δt − 0.05", r"\f:SimSun(压力) (MPa) Δt − 0.05"),
            ("直接差分（217 峰）", r"\f:SimSun(直接差分（)217 \f:SimSun(峰）)"),
            ("压差 Δp\n(MPa)", "\\f:SimSun(压差) Δp\n(MPa)"),
            (r"Ψ(\i(r) )", r"Ψ(\i(r) )"),
            (r"\f:SimSun(压力) P/MPa", r"\f:SimSun(压力) P/MPa"),
            ("%(1,@L)", "%(1,@L)"),
            ("（123）", "（123）"),
            ("", ""),
        ]
        for raw, expected in cases:
            with self.subTest(raw=raw):
                self.assertEqual(pub_text(raw), expected)

    def test_pub_verify_title_accepts_encoded_or_plain_and_rejects_corruption(self):
        capture = SCOPE["_pub_capture_title"]
        verify = SCOPE["_pub_verify_title"]

        def fake_layer(label_text, axis_title):
            lbl = None if label_text is None else SimpleNamespace(text=label_text)
            ax = SimpleNamespace(title=axis_title)
            return SimpleNamespace(label=lambda _k: lbl, axis=lambda _a: ax)

        raw = "压力 P/MPa"
        ren = SCOPE["_pub_text"](raw)
        localized = r"\f:默认: 宋体(压力) P/MPa"
        self.assertEqual(capture(fake_layer(ren, ren), "y", raw, ren), ren)
        self.assertEqual(capture(fake_layer(localized, localized), "y", raw, ren), localized)
        for bad_written in (raw, r"\f:默认: 宋体(压力) P/kPa", None):
            with self.assertRaises(RuntimeError):
                capture(fake_layer(bad_written, raw), "y", raw, ren)
        verify(fake_layer(localized, localized), "y", raw, localized)
        verify(fake_layer(localized, raw), "y", raw, localized)
        verify(fake_layer(None, ""), "x", "", "")
        for bad_label, bad_axis in [
            (raw, raw),
            (localized, "P/MPa"),
            (None, localized),
            (localized, "压力 P/kPa"),
        ]:
            with self.assertRaises(RuntimeError):
                verify(fake_layer(bad_label, bad_axis), "y", raw, localized)

    def test_pub_helper_records_style_and_flags_unsupported(self):
        rec = {"engine": "pyorigin"}
        helper = SCOPE["_PubHelper"](None, rec)
        helper.record_style("publication", "classic", "pyorigin_backend")
        self.assertEqual(
            rec["verification"],
            {
                "style_requested": "publication",
                "style_applied": "classic",
                "style_fallback": "pyorigin_backend",
            },
        )
        with self.assertRaises(RuntimeError):
            helper.unsupported_style("needs originpro")
        self.assertEqual(rec["error_code"], "unsupported_style")


if __name__ == "__main__":
    unittest.main()
