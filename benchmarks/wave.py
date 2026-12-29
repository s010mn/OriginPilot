"""Compare the synthetic narrow peak under full, uniform and bounded linear display."""
import argparse
import json
from pathlib import Path

import numpy as np


def select(x, y, limit):
    """Independent floating-point reference using NumPy interpolation."""
    anchors = sorted({0, int(np.argmin(y)), int(np.argmax(y)), len(x) - 1})
    keep = set(anchors)
    todo = list(zip(anchors, anchors[1:]))
    while todo:
        left, right = todo.pop()
        if right - left <= 1:
            continue
        sl = slice(left + 1, right)
        errors = abs(y[sl] - np.interp(x[sl], x[[left, right]], y[[left, right]]))
        i = int(errors.argmax())
        if errors[i] > limit:
            mid = left + 1 + i
            keep.add(mid)
            todo.extend([(left, mid), (mid, right)])
    return np.array(sorted(keep))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--csv", type=Path, help="optional fresh CSV path")
    args = parser.parse_args()
    x = np.arange(400001, dtype=np.int64)
    y = np.round(8 + 3*np.exp(-x/96000) + .35*np.sin(x/23200)
                 + 2.3*np.maximum(0, 1 - np.abs(x - 153713)/4), 6)
    bounded = select(x, y, .001)
    uniform = np.round(np.linspace(0, len(x)-1, len(bounded))).astype(int)
    results = {}
    for name, indices in (("full", x), ("uniform", uniform), ("bounded", bounded)):
        curve = np.interp(x, x[indices], y[indices])
        results[name] = dict(vertices=len(indices), max_error=float(abs(y-curve).max()),
                             peak_at=int(curve.argmax()), peak=float(curve.max()))
    if results["bounded"]["max_error"] > .001 or results["bounded"]["peak_at"] != 153713:
        raise RuntimeError("peak or bound regression")
    print(json.dumps(results, indent=2))
    if args.csv:
        with args.csv.open("x", encoding="utf-8", newline="") as out:
            np.savetxt(out, np.column_stack([x, y]), delimiter=",", header="time,signal",
                       comments="", fmt=["%d", "%.6f"])


if __name__ == "__main__":
    main()
