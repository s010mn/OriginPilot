"""Audit Origin exports for the two-detector calibration benchmark.

Runs offline with the Python 3.11+ standard library. It reads the bundled
examples/calibration.csv unless --source supplies a CSV with concentration, A,
A_sd, B, and B_sd columns. The input must have increasing concentrations,
varying responses, and positive standard deviations.

The SVG checks apply to Origin-scoped exports with linear, two-layer axes and
supported SVG markers and lines. They check rendered geometry against
independently calculated, unweighted OLS and the source uncertainties. The
file checks inspect the PNG header, PDF signature, and OPJU presence and hash.
Editable worksheet links, PDF/PNG render quality, and OPJU revision provenance
require separate inspection.

JSON reports pass, fail, or unknown per check. Exit 0 means no observed failure,
exit 1 means an observed failure, and exit 2 means invalid input or usage.
"""

import argparse
import csv
import hashlib
import json
import math
import re
import struct
import xml.etree.ElementTree as ET
from collections import defaultdict
from dataclasses import dataclass
from decimal import Decimal, DecimalException, localcontext
from pathlib import Path

SCOPE = "{http://www.originlab.com/namespaces/olab}scope"
NUMBER = re.compile(r"[-+]?(?:\d+(?:\.\d*)?|\.\d+)(?:[Ee][-+]?\d+)?")
TOL = 3.0  # SVG coordinate units; covers integer Origin quantization and marker centering.
SHAPES = {"circle", "ellipse", "polygon", "rect"}
REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_SOURCE = REPO_ROOT / "examples" / "calibration.csv"


def verdict(passed, **details):
    return {"status": "unknown" if passed is None else "pass" if passed else "fail", **details}


def numbers(text):
    return [float(item) for item in NUMBER.findall(text)]


def tag(element):
    return element.tag.rsplit("}", 1)[-1]


def content(element):
    return " ".join("".join(element.itertext()).split())


def points(element):
    if tag(element) == "line":
        return [tuple(float(element.attrib[key]) for key in pair)
                for pair in (("x1", "y1"), ("x2", "y2"))]
    if tag(element) in {"polyline", "polygon"}:
        values = numbers(element.attrib.get("points", ""))
        return list(zip(values[::2], values[1::2]))
    return []


def center(element):
    name = tag(element)
    if name in {"circle", "ellipse"}:
        return tuple(float(element.attrib[key]) for key in ("cx", "cy"))
    if name == "rect":
        x, y, w, h = [float(element.attrib.get(key, 0)) for key in ("x", "y", "width", "height")]
        return x + w / 2, y + h / 2
    vertices = points(element)
    if len(vertices) < 3:
        raise ValueError("marker polygon lacks vertices")
    return tuple(sum(items) / len(vertices) for items in zip(*vertices))


def color(element, attribute):
    style = {}
    for declaration in element.attrib.get("style", "").split(";"):
        if ":" in declaration:
            key, value = declaration.split(":", 1)
            style[key.strip()] = value.strip()
    return style.get(attribute, element.attrib.get(attribute, "")).lower()


def center_dot(element, shape, point):
    if tag(element) != "path" or tag(shape) != "rect":
        return False
    path = element.attrib.get("d", "")
    pair = rf"({NUMBER.pattern})[\s,]+({NUMBER.pattern})"
    match = re.fullmatch(rf"\s*M\s*{pair}\s*L\s*{pair}\s*", path)
    if not match or color(element, "stroke") != color(shape, "stroke"):
        return False
    x1, y1, x2, y2 = map(float, match.groups())
    return (
        y1 == y2 and 0 < abs(x2 - x1) <= TOL
        and max(abs((x1 + x2) / 2 - point[0]), abs(y1 - point[1])) <= 1
    )


def marker_shapes(elements):
    """Read Origin primitives, including a square followed by its center dot."""
    markers = []
    unsupported = False
    i = 0
    while i < len(elements):
        element = elements[i]
        kind = tag(element)
        if kind not in SHAPES:
            unsupported = True
            i += 1
            continue
        point = center(element)
        dot = i + 1 < len(elements) and center_dot(elements[i + 1], element, point)
        markers.append((point, (kind, color(element, "fill"), color(element, "stroke"), dot)))
        i += 2 if dot else 1
    return markers, unsupported


def max_distance(actual, expected):
    if not actual or len(actual) != len(expected):
        return math.inf
    return max(abs(a - b) for p, q in zip(actual, expected) for a, b in zip(p, q))


def numeric(value):
    return float(value.replace("−", "-").replace("–", "-"))


@dataclass(frozen=True)
class Axis:
    scale: float
    offset: float
    limits: tuple
    pixel_limits: tuple

    def pixel(self, value):
        return self.offset + self.scale * float(value)

    def value(self, pixel):
        return (pixel - self.offset) / self.scale


def axis(groups, layer, component):
    prefix = f"Layer{layer}.Axis{component}.SubAxis0."
    (line,) = groups[prefix + "Line"]
    ends = points(line)
    if len(ends) != 2:
        raise ValueError(f"{prefix}Line is not a simple axis")
    ticks = [points(elem)[0][component] for elem in groups[prefix + "Tick-Major"]]
    labels = [numeric(content(elem)) for elem in groups[prefix + "TickLabel-Major"]]
    if len(ticks) != len(labels) or len(ticks) < 2 or len(set(labels)) < 2:
        raise ValueError(f"{prefix} lacks paired major ticks")
    if not all(a < b for a, b in zip(labels, labels[1:])):
        raise ValueError(f"{prefix} labels are not in increasing data order")
    scale = (ticks[-1] - ticks[0]) / (labels[-1] - labels[0])
    if not scale or (component == 0 and scale < 0) or (component == 1 and scale > 0):
        raise ValueError(f"{prefix} has unsupported axis orientation")
    offset = ticks[0] - scale * labels[0]
    if max(abs(offset + value * scale - pixel) for value, pixel in zip(labels, ticks)) > 1.5:
        raise ValueError(f"{prefix} has unsupported nonlinear or mismatched major ticks")
    pixel_limits = tuple(sorted(end[component] for end in ends))
    limits = tuple(sorted((pixel - offset) / scale for pixel in pixel_limits))
    return Axis(scale, offset, limits, pixel_limits)


def upper_x_axis(groups, lower):
    try:
        return axis(groups, 0, 0), "major_ticks"
    except ValueError as error:
        prefix = "Layer0.Axis0.SubAxis0."
        (line,) = groups[prefix + "Line"]
        ends = points(line)
        if len(ends) != 2 or groups[prefix + "TickLabel-Major"]:
            raise error
        bounds = tuple(sorted(point[0] for point in ends))
        if max(abs(a - b) for a, b in zip(bounds, lower.pixel_limits)) > TOL:
            raise error
        upper_ticks = [points(tick)[0][0] for tick in groups[prefix + "Tick-Major"]]
        lower_ticks = [points(tick)[0][0] for tick in groups["Layer1.Axis0.SubAxis0.Tick-Major"]]
        if any(min(abs(upper - lower) for lower in lower_ticks) > TOL for upper in upper_ticks):
            raise error
        return Axis(lower.scale, lower.offset, tuple(map(lower.value, bounds)), bounds), "aligned_lower"


def model(path):
    columns = ("concentration", "A", "A_sd", "B", "B_sd")
    with path.open(encoding="utf-8-sig", newline="") as handle:
        reader = csv.DictReader(handle)
        if not set(columns).issubset(reader.fieldnames or ()):
            raise ValueError("source columns must include " + ", ".join(columns))
        rows = list(reader)
    if len(rows) < 3:
        raise ValueError("source must contain at least three data rows")
    try:
        data = {key: [Decimal(row[key]) for row in rows] for key in columns}
    except (TypeError, DecimalException) as error:
        raise ValueError("source values must be numbers") from error
    if any(not value.is_finite() for values in data.values() for value in values):
        raise ValueError("source values must be finite")
    x = data["concentration"]
    if any(a >= b for a, b in zip(x, x[1:])):
        raise ValueError("source concentrations must increase strictly")
    for detector in ("A", "B"):
        if len(set(data[detector])) < 2 or any(value <= 0 for value in data[detector + "_sd"]):
            raise ValueError(f"detector {detector} needs varying responses and positive standard deviations")
    with localcontext() as context:
        context.prec = 45
        n = Decimal(len(x))
        sx = sum(x)
        sxx = sum(value**2 for value in x)
        for key in ("A", "B"):
            y = data[key]
            sy = sum(y)
            slope = (n * sum(a * b for a, b in zip(x, y)) - sx * sy) / (n * sxx - sx**2)
            intercept = (sy - slope * sx) / n
            predicted = [slope * value + intercept for value in x]
            residuals = [a - b for a, b in zip(y, predicted)]
            total = sum(value**2 for value in y) - sy**2 / n
            data[key + "_fit"] = (slope, intercept, Decimal(1) - sum(r**2 for r in residuals) / total)
            data[key + "_residual"] = residuals
    return data


def match_markers(plots, expectations):
    candidates = {}
    unsupported = []
    for scope, elements in plots.items():
        if all(tag(element) in {"line", "polyline"} for element in elements):
            continue
        markers, uncertain = marker_shapes(elements)
        if uncertain or not markers:
            unsupported.append(scope)
            continue
        locations = sorted(point for point, _ in markers)
        styles = {style for _, style in markers}
        if len(styles) != 1:
            unsupported.append(scope)
            continue
        style, = styles
        candidates[scope] = (locations, style)

    errors = {
        key: {scope: max_distance(locations, expected) for scope, (locations, _) in candidates.items()}
        for key, expected in expectations.items()
    }
    results, matches = {}, {}
    for key, distances in errors.items():
        claimed = {scope for other, errors_for_other in errors.items() if other != key
                   for scope, delta in errors_for_other.items() if delta <= TOL}
        unclaimed = [(delta, scope) for scope, delta in distances.items() if scope not in claimed]
        passing = [scope for delta, scope in unclaimed if delta <= TOL]
        matches[key] = None
        if len(passing) == 1:
            scope, = passing
            matches[key] = scope, candidates[scope][1]
            results[key] = verdict(True, plot=scope, points=len(candidates[scope][0]),
                                   max_error=round(distances[scope], 3))
        elif passing or any(distances[scope] <= TOL for scope in claimed):
            results[key] = verdict(None, reason="multiple possible detector associations")
        elif unsupported:
            results[key] = verdict(None, reason="unsupported Origin marker geometry", scopes=unsupported)
        elif unclaimed:
            delta, scope = min(unclaimed)
            results[key] = verdict(False, plot=scope, points=len(candidates[scope][0]),
                                   max_error=round(delta, 3) if math.isfinite(delta) else None)
        else:
            results[key] = verdict(False, reason="missing separate detector marker plot")
    return results, matches


def match_line(plots, xaxis, yaxis, domain, slope, intercept):
    candidates = []
    for scope, elements in plots.items():
        segments = [points(element) for element in elements if tag(element) in {"line", "polyline"}]
        if len(segments) != len(elements) or not all(len(segment) >= 2 for segment in segments):
            continue
        ranges = sorted((min(x for x, _ in seg), max(x for x, _ in seg)) for seg in segments)
        if any(b - a <= 0 for a, b in ranges):
            continue
        gap = max((b[0] - a[1] for a, b in zip(ranges, ranges[1:])), default=0)
        if gap > max(TOL, 0.05 * (domain[1] - domain[0])):
            continue
        # A dashed export can end with an unpainted gap, including at a domain edge.
        edge_slack = TOL + max(gap, 0)
        if ranges[0][0] > domain[0] + edge_slack or ranges[-1][1] < domain[1] - edge_slack:
            continue
        delta = max(abs(y - yaxis.pixel(slope * xaxis.value(x) + intercept))
                    for segment in segments for x, y in segment)
        candidates.append((delta, scope, sum(map(len, segments)), len(segments), color(elements[0], "stroke")))
    if not candidates:
        supported = any(tag(element) in {"line", "polyline"} for elements in plots.values()
                        for element in elements)
        return verdict(False if supported else None, reason="no supported line spans the observed X domain")
    delta, scope, count, segments, stroke = min(candidates)
    return verdict(delta <= TOL, plot=scope, vertices=count, segments=segments,
                   stroke=stroke, max_error=round(delta, 3))


def bar_stations(elements):
    caps, stems = defaultdict(list), defaultdict(list)
    for element in elements:
        segment = points(element)
        if len(segment) != 2 or tag(element) not in {"line", "polyline"}:
            return None
        (x1, y1), (x2, y2) = segment
        if x1 != x2 and y1 != y2:
            return None
        if x1 == x2:
            stems[x1].extend((y1, y2))
        else:
            caps[(x1 + x2) / 2].append(y1)
    if not caps:
        return [(x, [min(ys), max(ys)]) for x, ys in sorted(stems.items())]
    if len(caps) != len(stems):
        return None
    # For small uncertainties Origin may draw a stem back toward the marker edge.
    # The caps still mark the two uncertainties and meet a stem at each end.
    stations = []
    for (x, ys), (stem_x, stem_ys) in zip(sorted(caps.items()), sorted(stems.items())):
        if abs(x - stem_x) > 1 or len(ys) > 2:
            return None
        if any(min(abs(y - endpoint) for endpoint in stem_ys) > 1 for y in ys):
            return None
        stations.append((x, sorted(ys)))
    return stations


def match_bars(plots, expected, marker):
    candidates = []
    for scope, elements in plots.items():
        stations = bar_stations(elements)
        if not stations:
            continue
        errors = []
        for x, endpoints in stations:
            ref_x, upper, lower = min(expected, key=lambda row: abs(row[0] - x))
            if abs(x - ref_x) > TOL:
                continue
            for y in endpoints:
                side, target = min(enumerate((upper, lower)), key=lambda item: abs(y - item[1]))
                errors.append((ref_x, side, abs(y - target)))
        upper_ok = len({x for x, side, delta in errors if side == 0 and delta <= TOL})
        lower_ok = len({x for x, side, delta in errors if side == 1 and delta <= TOL})
        delta = max((value for _, _, value in errors), default=math.inf)
        stroke = color(elements[0], "stroke")
        style_match = bool(marker and stroke in marker[1][1:3])
        candidates.append((upper_ok + lower_ok, style_match, -delta, scope, len(stations),
                           len(elements), upper_ok, lower_ok))
    if not candidates:
        return verdict(None, reason="no supported station-centered segments")
    _, style_match, neg_delta, scope, count, segments, upper_ok, lower_ok = max(candidates)
    return verdict(count == upper_ok == lower_ok == len(expected), plot=scope, stations=count,
                   segments=segments, upper_matches=upper_ok, lower_matches=lower_ok,
                   stroke_matches_marker=style_match,
                   max_endpoint_error=round(-neg_delta, 3) if math.isfinite(neg_delta) else None)


def legend(groups, marker_matches):
    elements = [element for name, group in groups.items()
                if name.startswith("Layer0") and ".Axis" not in name and ".Plot" not in name
                for element in group]
    text_rows = [element for element in elements if tag(element) == "text" and content(element)]
    available = [content(element) for element in text_rows]
    swatches, uncertain = marker_shapes([element for element in elements if tag(element) != "text"])
    matched = {}
    for key in ("A", "B"):
        index = next((i for i, element in enumerate(text_rows)
                      if re.fullmatch(rf"(?:Detector\s+)?{key}", content(element), flags=re.I)), None)
        if index is None:
            matched[key] = False
            continue
        label = text_rows[index]
        # Origin can export a narrow legend's "Detector" and letter as successive rows.
        if index and content(label) == key and content(text_rows[index - 1]).casefold() == "detector":
            label = text_rows[index - 1]
        if "y" not in label.attrib or not marker_matches[key]:
            matched[key] = None
            continue
        y = float(label.attrib["y"])
        x = float(label.attrib.get("x", "inf"))
        font = float(label.attrib.get("font-size", "0"))
        row_swatches = [
            style for (sx, sy), style in swatches
            if sx < x and abs(sy - (y - 0.35 * font)) <= max(font / 2, TOL)
        ]
        if marker_matches[key][1] in row_swatches:
            matched[key] = True
        else:
            matched[key] = False if row_swatches and not uncertain else None
    status = False if False in matched.values() else (None if None in matched.values() else True)
    return verdict(status, labels=available, matched_swatches=matched)


def group_elements(root):
    groups = defaultdict(list)
    for element in root.iter():
        scope = element.attrib.get(SCOPE)
        if scope:
            groups[scope].append(element)
    return groups


def audit_svg(path, data, residual_title):
    root = ET.parse(path).getroot()
    groups = group_elements(root)
    if not groups:
        return {"origin_scoped_geometry": verdict(None, reason="Origin SVG scopes unavailable")}
    result = {"origin_scoped_geometry": verdict(True)}
    layer_names = sorted({scope.split(".")[0] for scope in groups if scope.startswith("Layer")})
    result["layers"] = verdict(len(layer_names) == 2, observed=layer_names)
    if len(layer_names) != 2:
        return result
    try:
        y0, x1, y1 = [axis(groups, layer, component) for layer, component in ((0, 1), (1, 0), (1, 1))]
        x0, x0_calibration = upper_x_axis(groups, x1)
    except (ValueError, KeyError, IndexError) as error:
        result["axes_geometry"] = verdict(None, reason=str(error))
        return result
    result["layout"] = verdict(y0.pixel_limits[1] < y1.pixel_limits[0],
                               top=y0.pixel_limits, bottom=y1.pixel_limits)
    observed_titles = {
        name: [content(item) for item in groups[scope]]
        for name, scope in (("top_y", "Layer0.Axis1.SubAxis0.Title"),
                            ("bottom_y", "Layer1.Axis1.SubAxis0.Title"),
                            ("bottom_x", "Layer1.Axis0.SubAxis0.Title"))
    }
    result["axis_titles"] = verdict(
        observed_titles == {"top_y": ["Signal (mV)"], "bottom_y": [residual_title],
                            "bottom_x": ["Concentration (mg/L)"]},
        observed=observed_titles,
    )
    limit_tol = TOL / min(x0.scale, x1.scale)
    result["shared_x_limits"] = verdict(max(abs(a - b) for a, b in zip(x0.limits, x1.limits)) <= limit_tol,
                                         upper=[round(value, 6) for value in x0.limits],
                                         lower=[round(value, 6) for value in x1.limits],
                                         upper_calibration=x0_calibration)
    plots = [{} for _ in range(2)]
    transformed = False
    for scope, elems in groups.items():
        match = re.fullmatch(r"Layer([01])\.(?:Plot\d+|.*Reference.*)", scope, flags=re.I)
        if match:
            plots[int(match[1])][scope] = elems
            transformed |= any("transform" in element.attrib for element in elems)
    transformed |= any(tag(element) == "g" and "transform" in element.attrib for element in root.iter())
    if transformed:
        result["data_geometry"] = verdict(None, reason="transformed geometry is unsupported")
        return result
    x = data["concentration"]
    detectors = ("A", "B")
    upper_expected = {key: list(zip(map(x0.pixel, x), map(y0.pixel, data[key]))) for key in detectors}
    lower_expected = {key: list(zip(map(x1.pixel, x), map(y1.pixel, data[key + "_residual"])))
                      for key in detectors}
    upper_results, upper_markers = match_markers(plots[0], upper_expected)
    lower_results, lower_markers = match_markers(plots[1], lower_expected)
    for detector in detectors:
        y = data[detector]
        result[detector + "_scatter"] = upper_results[detector]
        result[detector + "_signed_residuals"] = lower_results[detector]
        expected_bars = [
            (x0.pixel(a), y0.pixel(b + sd), y0.pixel(b - sd))
            for a, b, sd in zip(x, y, data[detector + "_sd"])
        ]
        result[detector + "_uncertainty"] = match_bars(plots[0], expected_bars, upper_markers[detector])
        slope, intercept, _ = data[detector + "_fit"]
        result[detector + "_fit"] = match_line(
            plots[0], x0, y0, (x0.pixel(x[0]), x0.pixel(x[-1])), float(slope), float(intercept))
    result["zero_reference"] = match_line(plots[1], x1, y1, (x1.pixel(x[0]), x1.pixel(x[-1])), 0, 0)
    if x0_calibration == "aligned_lower":
        supported = all(check["status"] == "pass" for check in upper_results.values())
        shared_x = result["shared_x_limits"]
        if supported:
            shared_x["corroborating_upper_markers"] = sum(check["points"] for check in upper_results.values())
        else:
            shared_x["status"] = "unknown"
    for name, matches in (("upper", upper_markers), ("lower", lower_markers)):
        marks = [matches[key] for key in ("A", "B")]
        result[name + "_distinct_detector_styles"] = verdict(None if not all(marks) else marks[0][1] != marks[1][1])
    result["legend"] = legend(groups, upper_markers)
    result["editable_plot_and_source_links"] = verdict(None, reason="requires native OPJU reopening evidence")
    return result


def checksum(path):
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


def header(path, length):
    if not path.is_file():
        return b""
    with path.open("rb") as handle:
        return handle.read(length)


def audit_bundle(folder, stem, data, revised=False):
    svg = folder / (stem + ".svg")
    title = "Observed - fit (mV)" if revised else "Residual (mV)"
    png = header(folder / (stem + ".png"), 24)
    dimensions = struct.unpack(">II", png[16:24]) if png[:8] == b"\x89PNG\r\n\x1a\n" and png[12:16] == b"IHDR" and len(png) == 24 else ()
    pdf = header(folder / (stem + ".pdf"), 8)
    project = folder / (stem + ".opju")
    result = {
        "PNG_2400_width": verdict(bool(dimensions and dimensions[0] == 2400), dimensions=dimensions),
        "PDF_signature": verdict(pdf.startswith(b"%PDF-")),
        "OPJU_present": verdict(project.is_file() and project.stat().st_size > 0,
                               sha256=checksum(project) if project.is_file() else None),
    }
    try:
        result.update(audit_svg(svg, data, title))
    except OSError as error:
        result["SVG"] = verdict(False, reason=error.strerror or type(error).__name__)
    except (ET.ParseError, ValueError, KeyError, IndexError) as error:
        result["SVG"] = verdict(False, reason=str(error))
    return result


def semantic_svg(path):
    root = ET.parse(path).getroot()
    return [
        (scope, tag(element), sorted(element.attrib.items()), content(element))
        for element in root.iter()
        if (scope := element.attrib.get(SCOPE)) and scope != "Layer1.Axis1.SubAxis0.Title"
    ]


def audit_revision(first, revision, stem, revised_stem, expected_hash):
    first_svg = first / (stem + ".svg")
    revised_svg = revision / (revised_stem + ".svg")
    project = first / (stem + ".opju")
    result = {
        "first_OPJU_hash_preserved": verdict(
            checksum(project) == expected_hash.lower() if expected_hash and project.is_file() else None,
            expected_sha256=expected_hash),
        "OPJU_copy_provenance": verdict(None, reason="requires copy/edit logs and native reopening"),
    }
    if not first_svg.is_file() or not revised_svg.is_file():
        result["other_scoped_elements_equal"] = verdict(None, reason="missing comparison SVG")
        return result
    try:
        first_manifest, revised_manifest = map(semantic_svg, (first_svg, revised_svg))
    except OSError as error:
        result["other_scoped_elements_equal"] = verdict(None, reason=error.strerror or type(error).__name__)
    except ET.ParseError as error:
        result["other_scoped_elements_equal"] = verdict(None, reason=str(error))
    else:
        passed = first_manifest == revised_manifest if first_manifest and revised_manifest else None
        graphs = [defaultdict(list), defaultdict(list)]
        for manifest, groups in zip((first_manifest, revised_manifest), graphs):
            for scope, *record in manifest:
                groups[scope].append(record)
        before, after = graphs
        changes = {
            scope: [len(before[scope]), len(after[scope])]
            for scope in sorted(before.keys() | after.keys()) if before[scope] != after[scope]
        }
        result["other_scoped_elements_equal"] = verdict(
            passed, scoped_elements=[len(first_manifest), len(revised_manifest)], changed_scopes=changes)
    return result


def audit_report(path, data):
    with path.open(encoding="utf-8-sig") as handle:
        report = json.load(handle)
    try:
        for key in ("ols", "unweighted_free_intercept"):
            if key in report:
                report = report[key]
                break
        if report.get("result", {}).get("calibration"):
            report = {
                row["series"]: {"slope": row["slope"], "intercept": row["intercept"], "r2": row["r_squared"]}
                for row in report["result"]["calibration"]["fits"]
            }
        if report.get("A", {}).get("result"):
            native_report = {}
            for series in ("A", "B"):
                native = report[series]["result"]["data"]
                native_report[series] = {
                    "slope": native["Parameters"]["Slope"]["Value"],
                    "intercept": native["Parameters"]["Intercept"]["Value"],
                    "r2": native["RegStats"]["C1"]["RSqCOD"],
                }
            report = native_report
        errors = {
            series: {metric: abs(float(report[series][metric]) - float(reference))
                     for metric, reference in zip(("slope", "intercept", "r2"), data[series + "_fit"])}
            for series in ("A", "B")
        }
    except (AttributeError, KeyError, TypeError, ValueError):
        return verdict(None, reason="unsupported coefficient report schema")
    if any(not math.isfinite(error) for pair in errors.values() for error in pair.values()):
        return verdict(False, reason="report contains a non-finite coefficient")
    return verdict(all(error <= 1e-9 for pair in errors.values() for error in pair.values()), abs_errors=errors)


def public_label(folder):
    try:
        return folder.resolve().relative_to(REPO_ROOT).as_posix()
    except ValueError:
        return folder.name


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folders", nargs="+", type=Path, help="first-edition export folders")
    parser.add_argument("--source", default=DEFAULT_SOURCE, type=Path,
                        help="source CSV, default: examples/calibration.csv")
    parser.add_argument("--stem", default="calibration")
    parser.add_argument("--revision", type=Path, help="revision export folder for one first edition")
    parser.add_argument("--revision-stem", help="basename used for revision formats, defaults to --stem")
    parser.add_argument("--first-sha256", help="OPJU hash recorded before revision")
    parser.add_argument("--ols-report", type=Path, help="separately supplied JSON coefficient report")
    args = parser.parse_args()
    if args.revision and len(args.folders) != 1:
        parser.error("--revision requires exactly one first-edition folder")
    if args.first_sha256 and (not args.revision or not re.fullmatch(r"[a-fA-F0-9]{64}", args.first_sha256)):
        parser.error("--first-sha256 requires --revision and a 64-digit hex digest")
    if args.revision_stem and not args.revision:
        parser.error("--revision-stem requires --revision")
    names = (args.stem, args.revision_stem or args.stem)
    if any(not value.strip() or any(char in value for char in ("/", "\\", ":")) for value in names):
        parser.error("artifact stems must be filenames without directories")
    try:
        data = model(args.source)
        source_sha256 = checksum(args.source)
    except OSError as error:
        parser.error(error.strerror or type(error).__name__)
    except (ValueError, DecimalException, csv.Error) as error:
        parser.error(str(error))
    bundles = {}
    for folder in args.folders:
        label = public_label(folder)
        unique_label = label
        counter = 2
        while unique_label in bundles:
            unique_label = f"{label} ({counter})"
            counter += 1
        bundles[unique_label] = audit_bundle(folder, args.stem, data)
    reference = {
        key: dict(zip(("slope", "intercept", "r2"), map(str, data[key + "_fit"])))
        for key in ("A", "B")
    }
    report = {
        "source_rows": len(data["concentration"]),
        "source_sha256": source_sha256,
        "reference_decimal_ols": reference,
        "render_geometry_tolerance_svg_units": TOL,
        "bundles": bundles,
    }
    if args.revision:
        revised_stem = args.revision_stem or args.stem
        report["revision"] = audit_bundle(args.revision, revised_stem, data, revised=True)
        report["revision"].update(
            audit_revision(args.folders[0], args.revision, args.stem, revised_stem, args.first_sha256))
    if args.ols_report:
        try:
            report["coefficient_report"] = audit_report(args.ols_report, data)
        except OSError as error:
            report["coefficient_report"] = verdict(None, reason=error.strerror or type(error).__name__)
        except json.JSONDecodeError as error:
            report["coefficient_report"] = verdict(None, reason=str(error))
    print(json.dumps(report, indent=2, allow_nan=False))
    checks = [check for bundle in report["bundles"].values() for check in bundle.values()]
    checks.extend(report.get("revision", {}).values())
    if args.ols_report:
        checks.append(report["coefficient_report"])
    return int(any(check["status"] == "fail" for check in checks))


if __name__ == "__main__":
    raise SystemExit(main())
