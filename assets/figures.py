import math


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
