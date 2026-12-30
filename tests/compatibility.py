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

    def test_pub_clamp_zero_bounds_and_helper(self):
        clamp = SCOPE["_pub_clamp_zero_bounds"]
        self.assertEqual(clamp(-0.2, 5.2, 0.0, 5.0), 0.0)
        self.assertEqual(clamp(-0.04, 1.1, 0.1, 0.99), 0.0)
        self.assertEqual(clamp(0.1, 5.0, 0.15, 5.0), 0.0)
        self.assertIsNone(clamp(49.35, 50.05, 49.4, 50.0))
        self.assertIsNone(clamp(135.0, 825.0, 150.0, 810.0))
        self.assertIsNone(clamp(-46.0, 46.0, -35.0, 35.0))
        self.assertEqual(clamp(2.0, 10.0, 3.0, 9.0, force_zero=True), 0.0)

        class FakeLayer:
            def __init__(self, xlim, ylim):
                self.xlim = xlim
                self.ylim = ylim
            def set_xlim(self, begin=None, end=None):
                if begin is not None:
                    self.xlim = (begin, self.xlim[1], self.xlim[2])
            def set_ylim(self, begin=None, end=None):
                if begin is not None:
                    self.ylim = (begin, self.ylim[1], self.ylim[2])

        layer = FakeLayer((-0.5, 5.5, 1.0), (-0.05, 1.1, 0.2))
        helper = SCOPE["_PubHelper"](None, {})
        changed = helper.clamp_zero(layer, x=(0.15, 5.0), y=(0.0, 0.98))
        self.assertEqual(changed, {"x": 0.0, "y": 0.0})
        self.assertEqual(layer.xlim[0], 0.0)
        self.assertEqual(layer.ylim[0], 0.0)

        col_layer = FakeLayer((-0.5, 4.5, 1.0), (0.02, 0.25, 0.05))
        changed_col = helper.clamp_zero(col_layer, x=(0.0, 4.0), y=(0.03, 0.22), column=True)
        self.assertEqual(changed_col, {"y": 0.0})
        self.assertEqual(col_layer.xlim[0], -0.5)
        self.assertEqual(col_layer.ylim[0], 0.0)

    def test_pub_ref_lines_span_full_frame(self):
        added = []
        class FakeLine:
            def __init__(self, coords):
                self.coords = coords
                self.color = None
                self.width = None
                self.type = None
        class FakeLayer:
            xlim = (0.0, 5.25, 1.0)
            ylim = (0.0, 1.08, 0.2)
            def add_line(self, x1, y1, x2, y2):
                obj = FakeLine((x1, y1, x2, y2))
                added.append(obj)
                return obj

        helper = SCOPE["_PubHelper"](None, {})
        vl = helper.vline(FakeLayer(), 0.507, color="#A72061")
        hl = helper.hline(FakeLayer(), 0.5, dashed=False, width=0.8)
        self.assertEqual(vl.coords, (0.507, 0.0, 0.507, 1.08))
        self.assertEqual(vl.color, "#A72061")
        self.assertEqual(vl.type, 2)
        self.assertEqual(hl.coords, (0.0, 0.5, 5.25, 0.5))
        self.assertEqual(hl.color, "#767676")
        self.assertIsNone(hl.type)
        self.assertEqual(hl.width, 0.8)

    def test_pub_legend_inside_clamping_and_detection(self):
        class FakeLegend:
            def __init__(self, x, y, hw, hh, text="\\l(1) A"):
                self.vals = {"x": x, "y": y, "x1": x + hw, "y1": y + hh}
                self.ints = {}
                self.text = text
                self._hw = hw
                self._hh = hh
            def get_float(self, k):
                return self.vals[k]
            def set_float(self, k, v):
                self.vals[k] = v
                if k == "x":
                    self.vals["x1"] = v + self._hw
                elif k == "y":
                    self.vals["y1"] = v + self._hh
            def set_int(self, k, v):
                self.ints[k] = v

        class FakeLayer:
            def __init__(self, xlim, ylim, leg):
                self.xlim = xlim
                self.ylim = ylim
                self._leg = leg
            def label(self, name):
                if name in ("Legend", "legend"):
                    return self._leg
                return None
            def lt_exec(self, _cmd):
                pass
            def activate(self):
                pass

        leg_in = FakeLegend(4.9, 1.09, 0.4, 0.08)
        l1 = FakeLayer((0.0, 5.0, 1.0), (0.0, 1.1, 0.2), leg_in)
        helper = SCOPE["_PubHelper"](None, {})
        helper.legend(l1, small=True, pos="tr")
        self.assertEqual(leg_in.ints["attach"], 0)
        self.assertLessEqual(leg_in.vals["x"] + 0.4, 5.0)
        self.assertLessEqual(leg_in.vals["y"] + 0.08, 1.1)

        with self.assertRaises(ValueError):
            helper.legend(l1, pos=(0.5, 1.15))

        leg_out = FakeLegend(2.5, 1.25, 0.2, 0.05)
        l2 = FakeLayer((0.0, 5.0, 1.0), (0.0, 1.1, 0.2), leg_out)
        self.assertEqual(
            helper.check_legends([l1, l2]),
            {"legends_inside": False, "legends_checked": 2, "legends_outside": [2]},
        )
        self.assertEqual(
            helper.check_legends([l1]),
            {"legends_inside": True, "legends_checked": 1},
        )


if __name__ == "__main__":
    unittest.main()
