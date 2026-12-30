import math
import re


_PUB_COLORS = ("#0A6DAF", "#A72061", "#059244", "#AC5326", "#926AAD", "#767676")
_PUB_BAR_SINGLE = "#4A89BC"
_PUB_BAR_FILLS = ("#D9D9D9", "#4A89BC", "#C2E3D0", "#F6E4D0", "#F5EBF4", "#C9C9C9")
_PUB_ZERO_COLOR = "#767676"
_CJK_PUNCT = "\u3001\u3002\u300a\u300b\u3010\u3011\uff01\uff08\uff09\uff0c\uff1a\uff1b\uff1f"


def _is_cjk_ideograph(ch):
    return ("\u4e00" <= ch <= "\u9fff") or ("\u3400" <= ch <= "\u4dbf")


def _pub_text(text):
    if not isinstance(text, str) or not text or "\\" in text or "%(" in text:
        return text
    if not any(_is_cjk_ideograph(ch) for ch in text):
        return text
    out = []
    buf = []
    in_cjk = False
    for ch in text:
        flag = _is_cjk_ideograph(ch) or (ch in _CJK_PUNCT)
        if flag != in_cjk:
            if buf:
                seg = "".join(buf)
                if in_cjk and any(_is_cjk_ideograph(c) for c in seg):
                    out.append("\\f:SimSun(" + seg + ")")
                else:
                    out.append(seg)
                buf = []
            in_cjk = flag
        buf.append(ch)
    if buf:
        seg = "".join(buf)
        if in_cjk and any(_is_cjk_ideograph(c) for c in seg):
            out.append("\\f:SimSun(" + seg + ")")
        else:
            out.append(seg)
    return "".join(out)


def _pub_written_matches(rendered, written):
    if not isinstance(written, str):
        return False
    if written == rendered:
        return True
    parts = rendered.split("\\f:SimSun(")
    if len(parts) == 1:
        return False
    pattern = "^" + re.escape(parts[0])
    for part in parts[1:]:
        pattern += r"\\f:[^()\\]+\(" + re.escape(part)
    pattern += "$"
    return re.match(pattern, written) is not None


def _pub_capture_title(layer, axis, raw, rendered):
    if rendered == raw:
        return rendered
    key = {"x": "xb", "y": "yl", "z": "zb"}[axis]
    obj = layer.label(key)
    written = obj.text if obj is not None else None
    if not _pub_written_matches(rendered, written):
        raise RuntimeError("Origin altered formatted axis title while writing: " + axis)
    return written


def _pub_verify_title(layer, axis, raw, expected):
    key = {"x": "xb", "y": "yl", "z": "zb"}[axis]
    obj = layer.label(key)
    if raw == "":
        if obj is not None and obj.text != "":
            raise RuntimeError("Empty axis title did not survive saving: " + axis)
        return
    actual_axis = layer.axis(axis).title
    if expected == raw:
        if actual_axis != raw:
            raise RuntimeError("Axis title did not survive saving: " + axis)
        return
    if obj is None or obj.text != expected:
        raise RuntimeError("Formatted axis title did not survive saving: " + axis)
    if actual_axis not in (expected, raw):
        raise RuntimeError("Reopened axis title diverged from source: " + axis)


def _pub_style_axes(layer, small=False, show_x_labels=True):
    tick_pt = 12 if small else 16
    title_pt = 14 if small else 18
    show_x = 1 if show_x_labels else 0
    layer.lt_exec(
        "layer.x.showAxes=3; layer.y.showAxes=3;"
        "layer.x.thickness=0.70; layer.y.thickness=0.70;"
        "layer.x2.thickness=0.70; layer.y2.thickness=0.70;"
        "layer.x.color=color(0,0,0); layer.y.color=color(0,0,0);"
        "layer.x2.color=color(0,0,0); layer.y2.color=color(0,0,0);"
        "layer.x2.ticks=0; layer.y2.ticks=0; layer.x2.showlabel=0; layer.y2.showlabel=0;"
        "layer.x.ticks=1; layer.y.ticks=1; layer.x.minorTicks=0; layer.y.minorTicks=0;"
        "layer.x.ticklength=4.5; layer.y.ticklength=4.5;"
        "layer.x.grid.majorLines=0; layer.y.grid.majorLines=0;"
        "layer.x.grid.minorLines=0; layer.y.grid.minorLines=0;"
        'layer.x.label.font=font("Times New Roman"); layer.y.label.font=font("Times New Roman");'
        "layer.x.label.bold=0; layer.y.label.bold=0;"
        "layer.x.label.pt={0}; layer.y.label.pt={0};"
        "layer.y.showlabel=1; layer.x.showlabel={1}; layer.x.showLabels={1};".format(
            tick_pt, show_x
        )
    )
    for name in ("xb", "yl"):
        if layer.label(name) is not None:
            layer.lt_exec(
                '{0}.font=font("Times New Roman"); {0}.bold=0; {0}.fsize={1};'.format(
                    name, title_pt
                )
            )


def _pub_clamp_zero_bounds(lo, hi, data_min, data_max=None, force_zero=False):
    if data_min is None or not math.isfinite(data_min) or data_min < 0.0:
        return None
    if not math.isfinite(lo) or not math.isfinite(hi) or hi <= lo:
        return None
    if force_zero and lo != 0.0:
        return 0.0
    if lo < 0.0:
        return 0.0
    if (
        data_max is not None
        and math.isfinite(data_max)
        and data_max > data_min
        and lo > 0.0
        and data_min <= 0.15 * (data_max - data_min)
    ):
        return 0.0
    return None


def _pub_min_max(spec):
    if spec is None or spec is False:
        return None, None
    if spec is True:
        return 0.0, None
    vals = [float(v) for v in spec if v is not None and math.isfinite(float(v))]
    if not vals:
        return None, None
    return min(vals), max(vals)


def _pub_clamp_zero(layer, x=None, y=None, column=False):
    changed = {}
    if not column:
        xmin, xmax = _pub_min_max(x)
        if xmin is not None:
            lo, hi, _ = layer.xlim
            target = _pub_clamp_zero_bounds(lo, hi, xmin, xmax, force_zero=False)
            if target is not None:
                layer.set_xlim(begin=target)
                changed["x"] = target
    ymin, ymax = _pub_min_max(y)
    if ymin is not None:
        lo, hi, _ = layer.ylim
        target = _pub_clamp_zero_bounds(lo, hi, ymin, ymax, force_zero=bool(column))
        if target is not None:
            layer.set_ylim(begin=target)
            changed["y"] = target
    return changed


def _pub_ref_line(layer, orient, value, color=None, width=0.65, dashed=True):
    v = float(value)
    if not math.isfinite(v):
        raise ValueError("Reference line position must be finite")
    if orient == "v":
        lo, hi, _ = layer.ylim
        if not (math.isfinite(lo) and math.isfinite(hi) and lo != hi):
            raise RuntimeError("Layer Y limits are invalid for vline")
        line = layer.add_line(v, float(lo), v, float(hi))
    elif orient == "h":
        lo, hi, _ = layer.xlim
        if not (math.isfinite(lo) and math.isfinite(hi) and lo != hi):
            raise RuntimeError("Layer X limits are invalid for hline")
        line = layer.add_line(float(lo), v, float(hi), v)
    else:
        raise ValueError("Unknown reference line orientation: " + str(orient))
    if line is None:
        raise RuntimeError("Origin could not add reference line")
    line.color = color or _PUB_ZERO_COLOR
    line.width = float(width)
    if dashed:
        line.type = 2
    return line


def _pub_place_legend_inside(layer, leg, pos):
    x0, x1, _ = layer.xlim
    y0, y1, _ = layer.ylim
    xmin, xmax = (x0, x1) if x0 <= x1 else (x1, x0)
    ymin, ymax = (y0, y1) if y0 <= y1 else (y1, y0)
    sx = xmax - xmin
    sy = ymax - ymin
    if not (math.isfinite(sx) and math.isfinite(sy) and sx > 0.0 and sy > 0.0):
        return
    if isinstance(pos, str):
        presets = {"tr": (0.97, 0.97), "tl": (0.03, 0.97), "br": (0.97, 0.03), "bl": (0.03, 0.03)}
        if pos not in presets:
            raise ValueError("Legend pos must be tr, tl, br, bl, or (rx, ry)")
        rx, ry = presets[pos]
        snap_corner = pos
    else:
        rx, ry = float(pos[0]), float(pos[1])
        if not (0.0 < rx < 1.0 and 0.0 < ry < 1.0):
            raise ValueError("Legend pos fractions must lie strictly inside (0, 1)")
        snap_corner = None
    leg.set_int("attach", 0)
    lx = float(leg.get_float("x"))
    ly = float(leg.get_float("y"))
    lx1 = float(leg.get_float("x1"))
    ly1 = float(leg.get_float("y1"))
    hw = abs(lx1 - lx) if (math.isfinite(lx) and math.isfinite(lx1) and abs(lx1 - lx) < sx) else 0.0
    hh = abs(ly1 - ly) if (math.isfinite(ly) and math.isfinite(ly1) and abs(ly1 - ly) < sy) else 0.0
    pad_x = 0.03 * sx
    pad_y = 0.03 * sy
    cx_lo = min(xmin + pad_x + hw, xmin + 0.5 * sx)
    cx_hi = max(xmax - pad_x - hw, xmin + 0.5 * sx)
    cy_lo = min(ymin + pad_y + hh, ymin + 0.5 * sy)
    cy_hi = max(ymax - pad_y - hh, ymin + 0.5 * sy)
    if snap_corner == "tr":
        tx, ty = cx_hi, cy_hi
    elif snap_corner == "tl":
        tx, ty = cx_lo, cy_hi
    elif snap_corner == "br":
        tx, ty = cx_hi, cy_lo
    elif snap_corner == "bl":
        tx, ty = cx_lo, cy_lo
    else:
        tx = min(max(xmin + rx * sx, cx_lo), cx_hi)
        ty = min(max(ymin + ry * sy, cy_lo), cy_hi)
    leg.set_float("x", tx)
    leg.set_float("y", ty)


def _legend_inside_layer(layer, leg):
    x0, x1, _ = layer.xlim
    y0, y1, _ = layer.ylim
    xmin, xmax = (x0, x1) if x0 <= x1 else (x1, x0)
    ymin, ymax = (y0, y1) if y0 <= y1 else (y1, y0)
    sx = xmax - xmin
    sy = ymax - ymin
    if not (math.isfinite(sx) and math.isfinite(sy) and sx > 0.0 and sy > 0.0):
        return True
    lx = float(leg.get_float("x"))
    ly = float(leg.get_float("y"))
    lx1 = float(leg.get_float("x1"))
    ly1 = float(leg.get_float("y1"))
    if not (math.isfinite(lx) and math.isfinite(ly)):
        return True
    hw = abs(lx1 - lx) if (math.isfinite(lx1) and abs(lx1 - lx) < sx) else 0.0
    hh = abs(ly1 - ly) if (math.isfinite(ly1) and abs(ly1 - ly) < sy) else 0.0
    tol_x = 0.005 * sx
    tol_y = 0.005 * sy
    return (
        lx - hw >= xmin - tol_x
        and lx + hw <= xmax + tol_x
        and ly - hh >= ymin - tol_y
        and ly + hh <= ymax + tol_y
    )


def _check_legends_inside(graph):
    checked = 0
    outside = []
    for i, layer in enumerate(graph):
        if layer.label("zb") is not None:
            continue
        leg = layer.label("Legend")
        if leg is None:
            leg = layer.label("legend")
        if leg is None:
            continue
        txt = getattr(leg, "text", "")
        if isinstance(txt, str) and not txt.strip():
            continue
        checked += 1
        if not _legend_inside_layer(layer, leg):
            outside.append(i + 1)
    if checked == 0:
        return None
    info = {"legends_inside": len(outside) == 0, "legends_checked": checked}
    if outside:
        info["legends_outside"] = outside
    return info


def _pub_style_legend(layer, small=False, pos=None):
    leg = layer.label("Legend")
    if leg is None:
        leg = layer.label("legend")
    if leg is not None:
        leg_pt = 12 if small else 14
        if hasattr(layer, "activate"):
            layer.activate()
        if hasattr(leg, "set_int"):
            leg.set_int("background", 0)
        layer.lt_exec(
            'legend.background=0; legend.font=font("Times New Roman");'
            "legend.bold=0; legend.fsize={0};".format(leg_pt)
        )
        if pos is not None:
            _pub_place_legend_inside(layer, leg, pos)


def _pub_style_column(layer, curve, index=0, total=2, color=None):
    fill = color or (_PUB_BAR_SINGLE if total == 1 else _PUB_BAR_FILLS[index % len(_PUB_BAR_FILLS)])
    curve.color = fill
    ref = curve.lt_range() if hasattr(curve, "lt_range") else None
    if isinstance(ref, str) and ref:
        layer.lt_exec(
            "{range opBar=" + ref + "; set opBar -pbc 1; set opBar -pbw 0.60; set opBar -pbs 0;}"
        )
    elif hasattr(curve, "set_cmd"):
        curve.set_cmd("-pbc 1", "-pbw 0.60", "-pbs 0")


class _PubHelper(object):
    colors = _PUB_COLORS
    bar_single = _PUB_BAR_SINGLE
    bar_fills = _PUB_BAR_FILLS
    zero_color = _PUB_ZERO_COLOR

    def __init__(self, op_mod, rec):
        self._op = op_mod
        self._rec = rec

    @property
    def engine(self):
        return self._rec.get("engine")

    def text(self, value):
        return _pub_text(value)

    def axes(self, layer, small=False, show_x_labels=True):
        _pub_style_axes(layer, small=small, show_x_labels=show_x_labels)

    def clamp_zero(self, layer, x=None, y=None, column=False):
        return _pub_clamp_zero(layer, x=x, y=y, column=column)

    def vline(self, layer, x, color=None, width=0.65, dashed=True):
        return _pub_ref_line(layer, "v", x, color=color, width=width, dashed=dashed)

    def hline(self, layer, y, color=None, width=0.65, dashed=True):
        return _pub_ref_line(layer, "h", y, color=color, width=width, dashed=dashed)

    def legend(self, layer, small=False, pos=None):
        _pub_style_legend(layer, small=small, pos=pos)

    def check_legends(self, graph):
        return _check_legends_inside(graph)

    def column(self, layer, curve, index=0, total=2, color=None):
        _pub_style_column(layer, curve, index=index, total=total, color=color)

    def capture_title(self, layer, axis, raw, rendered):
        return _pub_capture_title(layer, axis, raw, rendered)

    def verify_title(self, layer, axis, raw, expected):
        _pub_verify_title(layer, axis, raw, expected)

    def record_style(self, requested, applied, fallback=None):
        info = {"style_requested": requested, "style_applied": applied}
        if fallback is not None:
            info["style_fallback"] = fallback
        self._rec.setdefault("verification", {}).update(info)

    def unsupported_style(self, message):
        self._rec["error_code"] = "unsupported_style"
        raise RuntimeError(message)


def _axis_title(layer, axis, value):
    key = {"x": "xb", "y": "yl", "z": "zb"}[axis]
    obj = layer.label(key)
    if obj is None:
        layer.lt_exec("label -" + key + " Title;")
        obj = layer.label(key)
    if obj is None:
        raise RuntimeError("Origin could not create axis title " + key)
    obj.text = value
    if axis == 'z' and layer.label('zf') is not None:
        layer.label('zf').text = value


def _axis_info(layer, axis):
    target = layer.axis(axis)
    limits = [float(value) for value in target.limits]
    if not all(math.isfinite(v) for v in limits):
        raise RuntimeError("Origin returned a non-finite axis limit")
    return {"title": target.title, "range": limits[:2], "step": limits[2]}


def _plot_info(layer, plot, index):
    def optional(method):
        try:
            return getattr(plot.obj, method)()
        except (AttributeError, RuntimeError, TypeError):
            return None

    data = {"index": index, "name": optional("GetName"), "dataset": optional("GetDatasetName")}
    try:
        data["color"] = "#{:02X}{:02X}{:02X}".format(*plot.color)
    except (AttributeError, RuntimeError, TypeError, ValueError):
        data["color"] = None
    try:
        ref = plot.lt_range()
    except (AttributeError, RuntimeError, TypeError):
        ref = None
    data["ref"] = ref
    type_id = None
    if isinstance(ref, str) and ref:
        try:
            import originpro as _op
            layer.lt_exec("opPlotId=-1;{range opItem=" + ref + ";get opItem -pt opPlotId;}")
            try:
                raw = _op.lt_float("opPlotId")
            finally:
                _op.lt_exec("del -v opPlotId;")
            if math.isfinite(raw):
                val = int(round(raw))
                if val >= 0:
                    type_id = val
        except (ImportError, AttributeError, RuntimeError, TypeError, ValueError):
            type_id = None
    data["type_id"] = type_id
    return data


def _graph_info(graph):
    result = []
    for i, layer in enumerate(graph):
        plots = layer.plot_list()
        result.append({"layer": i + 1, "x": _axis_info(layer, "x"), "y": _axis_info(layer, "y"),
                       "plots": [_plot_info(layer, p, j + 1) for j, p in enumerate(plots)]})
        if layer.label("zb") is not None:
            result[-1]["z"] = _axis_info(layer, "z")
            if layer.label("zf") is not None:
                result[-1]["z"]["front"] = layer.label("zf").text
    return {"name": graph.name, "layers": result}


def _project_graphs(op):
    result = []
    for graph in op.pages("g"):
        try:
            result.append(_graph_info(graph))
        except Exception as exc:
            result.append({"name": graph.name, "layers": None, "unavailable": type(exc).__name__})
    return result


def _sample_tables(op, rows):
    import json

    results = []
    list_separator_bytes = 2
    remaining_cells = 200000
    remaining_bytes = 8 * 1024 * 1024 - list_separator_bytes
    encoder = json.JSONEncoder(ensure_ascii=False, allow_nan=False)
    oversized = "inspect --rows exceeds the 8 MiB sample reply budget"

    def charge(value):
        nonlocal remaining_bytes
        remaining_bytes -= list_separator_bytes
        for part in encoder.iterencode(value):
            remaining_bytes -= len(part.encode("utf-8"))
            if remaining_bytes < 0:
                raise ValueError(oversized)

    def bounded(values):
        out = []
        for value in values:
            if isinstance(value, float) and not math.isfinite(value):
                value = None
            if not isinstance(value, (int, float, str, bool, type(None))):
                value = str(value)
            if isinstance(value, str) and len(value) > remaining_bytes:
                raise ValueError(oversized)
            out.append(value)
        return out

    for book in op.pages("w"):
        for sheet in book:
            n = min(rows, sheet.rows)
            remaining_cells -= n * sheet.cols
            if remaining_cells < 0 or sheet.cols > 4096:
                raise ValueError("inspect --rows exceeds the 200000 cell reply budget")
            sample = {"type": "worksheet", "book": book.name, "sheet": sheet.name,
                      "columns": [], "rows": sheet.rows, "sampled": n}
            charge(sample)
            for i in range(sheet.cols):
                values = bounded(sheet.obj[i].GetData(0, n - 1) if n else [])
                if len(values) > n:
                    raise ValueError("Origin returned too many worksheet rows")
                # A worksheet column can end before the end of its sheet.
                values.extend([None] * (n - len(values)))
                column = {"name": sheet.get_label(i, "L"), "values": values}
                charge(column)
                sample["columns"].append(column)
            results.append(sample)
    for book in op.pages("m"):
        for sheet in book:
            nr, nc = sheet.shape
            n = min(nr, rows)
            total = nr * nc * sheet.depth
            remaining_cells -= n * nc * sheet.depth
            if total > 2000000 or remaining_cells < 0:
                raise ValueError("Matrix too large for inspect --rows")
            for j in range(sheet.depth):
                sample = {"type": "matrix", "book": book.name, "sheet": sheet.name,
                          "index": j + 1, "xy": list(sheet.xymap), "rows": nr,
                          "columns": nc, "sampled": n, "values": []}
                charge(sample)
                values = sheet.obj.MatrixObjects(j).GetData() if n else []
                if n and len(values) != nr:
                    raise ValueError("Origin matrix row count differs from its reported shape")
                for row in values[:n]:
                    if len(row) != nc:
                        raise ValueError("Origin matrix column count differs from its reported shape")
                    cells = bounded(row)
                    charge(cells)
                    sample["values"].append(cells)
                results.append(sample)
    return results
