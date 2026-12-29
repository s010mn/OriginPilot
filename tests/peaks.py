import json
from pathlib import Path
import unittest


_runtime = {}
for file in ("operations.py", "peaks.py"):
    path = Path(__file__).resolve().parents[1] / "assets" / file
    exec(compile(path.read_text(encoding="utf-8-sig"), str(path), "exec"), _runtime)


def measure(x, y, **options):
    result = _runtime["_analyze_peaks"](dict(x="t", y="v", **options),
                                        dict(t=x, v=y, blank=[2*t+1 for t in x]),
                                        _runtime["_smooth"])
    json.dumps(result, allow_nan=False)
    return result


class Peaks(unittest.TestCase):
    def test_nonuniform_plateau_and_clipped_area(self):
        for settings in (dict(baseline="linear", slope=2, intercept=1),
                         dict(baseline="endpoints"), dict(baseline="blank")):
            derived, summary, info = measure([0, 1, 3, 4], [1, 7, 11, 9],
                                             windows=[[0.5, 3.5]], **settings)
            self.assertEqual(derived["corrected"], [0, 4, 4, 0])
            self.assertEqual(summary, dict(x=[1], y=[7], height=[4], area=[11],
                                           fwhm=[3], left=[0.5], right=[3.5]))
            self.assertEqual(info["peaks"][0]["x"], 1)

    def test_separation_and_selection(self):
        x, y = [0, 1, 2, 7, 8], [0, 3, 0, 4, 0]
        _, summary, _ = measure(x, y, min_distance=6)
        self.assertEqual(summary["area"], [3, 12])
        self.assertEqual(summary["fwhm"], [1, 3])
        for options in (dict(min_distance=6.1), dict(min_height=4), dict(max_peaks=1),
                        dict(windows=[[0, 8]])):
            self.assertEqual(measure(x, y, **options)[1]["x"], [7])
        self.assertEqual(measure(x, y, windows=[[1, 2], [2, 7]])[1]["x"], [1, 7])

    def test_smoothing_preserves_source_signal(self):
        _, summary, _ = measure(list(range(7)), [0, 0, 0, 6, 0, 0, 0], smooth=3)
        self.assertEqual(summary["height"], [2])
        self.assertEqual(summary["y"], [6])
        self.assertEqual(summary["area"], [6])
        self.assertEqual(summary["fwhm"], [3])

    def test_invalid_data_and_missing_crossings(self):
        for x, y, options in [
                ([0, 1, 1], [0, 2, 0], {}),
                ([0, 1, 2], [0, 2, 1.5], {}),
                ([0, 1, 2], [0, 0, 0], {}),
                ([0, 1, 2], [0, 2, 0], {"smooth": 2}),
                ([0, 1, 2], [0, 2, 0], {"windows": [[0, 0.9]]}),
                ([0, 1, 2], [0, 2, 0], {"windows": [[-1, 2]]}),
                ([0, 1, 2], [0, float("nan"), 0], {})]:
            with self.assertRaises(ValueError):
                measure(x, y, **options)


if __name__ == "__main__":
    unittest.main()
