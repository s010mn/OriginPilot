import math
from bisect import bisect_left, bisect_right


def _peak_baseline(step, cols, x, y):
    mode = step.get("baseline")
    if mode in (None, "zero"):
        return [0.0] * len(x)
    if mode == "linear":
        slope = step.get("slope") or 0.0
        intercept = step.get("intercept") or 0.0
        return [slope * t + intercept for t in x]
    if mode == "endpoints":
        n = step.get("edge_points") or 1
        if n*2 > len(x):
            raise ValueError("Baseline averaging regions overlap")
        a, b = math.fsum(x[:n])/n, math.fsum(x[-n:])/n
        start, end = math.fsum(y[:n])/n, math.fsum(y[-n:])/n
        return [start+(end-start)*((t-a)/(b-a)) for t in x]
    if mode not in cols or len(cols[mode]) != len(x):
        raise ValueError("Missing or mismatched baseline column: " + mode)
    return list(cols[mode])


def _peak_candidates(signal, threshold):
    i = 1
    while i < len(signal) - 1:
        start = i
        while i + 1 < len(signal) and signal[i+1] == signal[start]:
            i += 1
        if (i + 1 < len(signal) and signal[start-1] < signal[start] > signal[i+1]
                and signal[start] > 0 and signal[start] >= threshold):
            yield (start + i) // 2
        i += 1


def _peak_ranges(step, x, signal):
    candidates = list(_peak_candidates(signal, step.get("min_height") or 0))
    windows = step.get("windows") or []
    limit = step.get("max_peaks")
    distance = step.get("min_distance") or 0
    if distance < 0 or (limit is not None and limit < 1):
        raise ValueError("Invalid peak count or minimum distance")
    if windows:
        selected = []
        last = x[0]
        for left, right in windows:
            if not last <= left < right <= x[-1]:
                raise ValueError("Peak windows must be ordered, disjoint and within X")
            start = bisect_left(candidates, bisect_left(x, left))
            end = bisect_left(candidates, bisect_right(x, right))
            if start == end:
                raise ValueError("No eligible peak in [{}, {}]".format(left, right))
            i = max(candidates[start:end], key=signal.__getitem__)
            if selected and (i == selected[-1][0] or x[i] - x[selected[-1][0]] < distance):
                raise ValueError("Window maxima coincide or violate min_distance")
            selected.append((i, left, right))
            last = right
        if limit and len(selected) > limit:
            raise ValueError("More peak windows than max_peaks")
        return selected

    indices = []
    for i in sorted(candidates, key=signal.__getitem__, reverse=True):
        k = bisect_left(indices, i)
        if ((k and x[i] - x[indices[k-1]] < distance) or
                (k < len(indices) and x[indices[k]] - x[i] < distance)):
            continue
        indices.insert(k, i)
        if len(indices)>512:
            raise ValueError("More than 512 peaks. Set min_height, min_distance or max_peaks")
        if len(indices) == limit:
            break
    if not indices:
        raise ValueError("No positive interior peak meets the threshold")
    bounds = [x[0]]
    for a, b in zip(indices, indices[1:]):
        valley = min(range(a+1, b), key=signal.__getitem__)
        bounds.append(x[valley])
    bounds.append(x[-1])
    return list(zip(indices, bounds, bounds[1:]))


def _peak_area(x, corrected, left, right):
    pieces = []
    for j in range(bisect_right(x, left)-1, bisect_left(x, right)):
        a, b = max(left, x[j]), min(right, x[j+1])
        u, v = corrected[j], corrected[j+1]
        dx = x[j+1] - x[j]
        ya = u if a == x[j] else u + (v-u) * ((a-x[j])/dx)
        yb = v if b == x[j+1] else u + (v-u) * ((b-x[j])/dx)
        pieces.append((ya * 0.5 + yb * 0.5) * (b-a))
    return math.fsum(pieces)


def _peak_crossing(x, signal, i, direction):
    half = signal[i] * 0.5
    j = i + direction
    while 0 <= j < len(x):
        if signal[j] <= half:
            k = j - direction
            fraction = (half - signal[j]) / (signal[k] - signal[j])
            return x[j] + fraction * (x[k] - x[j])
        j += direction
    raise ValueError("Missing half-height crossing for peak at X={}".format(x[i]))


def _analyze_peaks(step, cols, smooth):
    x, y = cols[step["x"]], cols[step["y"]]
    if len(x) != len(y) or len(x) < 3 or not all(math.isfinite(t) for t in x):
        raise ValueError("Peaks require at least three matching finite observations")
    if any(a >= b for a, b in zip(x, x[1:])):
        raise ValueError("Peak X must be strictly increasing")
    width = step.get("smooth", 0)
    if width < 0 or (width and width % 2 == 0):
        raise ValueError("Peak smoothing width must be zero or odd")
    baseline = _peak_baseline(step, cols, x, y)
    corrected = [v - base for v, base in zip(y, baseline)]
    if not all(math.isfinite(v) for v in corrected):
        raise ValueError("Non-finite peak data or baseline")
    signal = smooth(corrected, width)
    derived = dict(baseline=baseline, corrected=corrected, smoothed=signal)
    peaks = []
    for i, left, right in _peak_ranges(step, x, signal):
        fwhm = _peak_crossing(x, signal, i, 1) - _peak_crossing(x, signal, i, -1)
        area = _peak_area(x, corrected, left, right)
        row = dict(x=x[i], y=y[i], height=signal[i], area=area, fwhm=fwhm,
                   left=left, right=right)
        if fwhm <= 0 or not all(math.isfinite(v) for v in row.values()):
            raise ValueError("Invalid peak measurements at X={}".format(x[i]))
        peaks.append(row)
    summary = {key: [row[key] for row in peaks] for key in peaks[0]}
    info = dict(count=len(peaks), peaks=peaks, baseline=step.get("baseline") or "zero",
                smooth=width, definitions={
                    "x": "Positive local maximum, middle source row of plateau (left on ties)",
                    "y": "Original Y at the selected source row",
                    "height": "Baseline-corrected Y after centered truncated mean smoothing",
                    "area": "Signed trapezoidal integral of unsmoothed corrected Y over [left,right]",
                    "bounds": "Closed X windows or trace endpoints and intervening smoothed minima",
                    "fwhm": "Nearest linearly interpolated half-height crossings on the smoothed trace"
                })
    return derived, summary, info
