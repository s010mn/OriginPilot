"""Offline, synthetic tests for the Origin SVG interval check."""
import ast
import io
import json
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

SOURCE = (Path(__file__).resolve().parents[1] / "assets/intervals.py").read_text(encoding="utf-8")
SCOPE = {}
exec(compile(SOURCE, "intervals.py", "exec"), SCOPE)
LAYER = SimpleNamespace(xlim=(-5, 5, 1), ylim=(0, 20, 5),
                        get_float=dict(left=10, top=20, width=80, height=60).__getitem__)
SVG = ('<svg xmlns="http://www.w3.org/2000/svg" xmlns:olab="http://www.originlab.com/namespaces/olab" '
       'viewBox="10,20 200,100"><defs><mask id="m"><rect x="30" y="40" width="160" height="60" '
       'fill="white"/></mask></defs><g mask="url(#m)">{}</g></svg>')


def cap(y, plot=1):
    return (f'<polyline olab:scope="Layer0.Plot{plot}" points="105,{y} 115,{y}" '
            'style="stroke: #145388;stroke-width: 2"/>')


def check(content, x=(0,), series=((2, [10], [2]),), template=SVG):
    with patch("builtins.open", return_value=io.BytesIO(template.format(content).encode())):
        return SCOPE["_verify_intervals"]("memory.svg", LAYER, x, series)


class Intervals(unittest.TestCase):
    def test_replicates_and_separate_plots(self):
        ast.parse(SOURCE, feature_version=(3, 7))
        stem = cap(64).replace("115,64", "105,70")
        first = (stem + cap(64) + cap(76))*2
        second = cap(52, 4) + cap(58, 4) + cap(67, 4) + cap(73, 4)
        series = [(2, [10, 10], [2, 2]), (5, [15, 10], [1, 1])]
        result = check(first + second, [0, 0], series)
        self.assertEqual(json.loads(json.dumps(result, allow_nan=False)), {
            "series": 2, "caps": 8, "intervals": 4, "max_deviation_svg": 0,
            "subpixel_intervals": 0})
        with self.assertRaises(RuntimeError):
            check(first + second.replace(cap(58, 4), ""), [0, 0], series)

    def test_missing_shifted_copied_or_hidden(self):
        pair = cap(64) + cap(76)
        for bad in ("", cap(76), cap(64), cap(64)*2, pair + cap(76), cap(62) + cap(76),
                    pair.replace("115,", "130,"), pair.replace("64", "nan"),
                    pair.replace("stroke-width: 2", "stroke-opacity: 0"), cap(64, 2) + cap(76),
                    pair.replace("polyline", "path"), '<g visibility="hidden">' + pair + '</g>'):
            with self.subTest(bad=bad), self.assertRaises(RuntimeError):
                check(bad)

    def test_bad_frame_or_unsupported_svg(self):
        for template in (SVG[:-8], SVG.replace("width=\"160\"", "width=\"40\""),
                         SVG.replace("<g ", '<g transform="scale(2)" '), SVG.replace("viewBox", "box")):
            with self.subTest(template=template), self.assertRaises(RuntimeError):
                check(cap(64) + cap(76), template=template)

    def test_subpixel_pair_still_needs_both_caps(self):
        series = [(2, [10], [0.1])]
        result = check(cap(70)*2, series=series)
        self.assertEqual(result["subpixel_intervals"], 1)
        self.assertAlmostEqual(result["max_deviation_svg"], .3)
        with self.assertRaises(RuntimeError):
            check(cap(70), series=series)


if __name__ == "__main__":
    unittest.main()
