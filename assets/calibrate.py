"""Native calibration graph with measured uncertainties and signed residuals."""
import json
import math


def _limits(low, high, divisions, headroom=0):
    """Use rounded tick increments and leave a margin even for exact fits."""
    span = high - low
    if not span:
        span = max(1.0, abs(low)) * 0.1
    low -= span * 0.04
    high += span * (0.04 + headroom)
    unit = 10.0 ** math.floor(math.log10((high-low) / divisions))
    step = next(c*unit for c in (1, 2, 2.5, 5, 10) if c*unit >= (high-low)/divisions)
    return math.floor(low/step)*step, math.ceil(high/step)*step, step


def _frame(layer, top, height, pub_mode=False):
    layer.set_int("unit", 1)
    for key, value in (("width", 78), ("height", height), ("left", 16), ("top", top)):
        layer.set_float(key, value)
    if not pub_mode:
        layer.lt_exec("layer.x.label.font=font(Arial); layer.y.label.font=font(Arial);")


def _fit_with_origin(book, sheet, spec):
    """让 Origin 用同样的 X/Y 重算。误差列仅供显示，不向拟合器传入。"""
    native = []
    for i, reference in enumerate(spec["fits"]):
        fit = op.LinearFit()
        fit.set_data(sheet, 0, i+1)
        result = fit.result()
        params, stats = result["Parameters"], result["RegStats"]["C1"]
        values = {"slope": float(params["Slope"]["Value"]),
                  "intercept": float(params["Intercept"]["Value"]),
                  "r_squared": float(stats["RSqCOD"])}
        if int(stats["N"]) != spec["rows"]:
            raise RuntimeError("Origin used a different observation count")
        for field, value in values.items():
            if not math.isclose(value, reference[field], rel_tol=1e-9, abs_tol=1e-12):
                raise RuntimeError(f"Origin and offline OLS disagree for {reference['series']} {field}")
        native.append(dict(values, series=reference["series"], rmse=reference["rmse"]))
    model = book.add_sheet("OLS")
    fields = ("series", "slope", "intercept", "r_squared", "rmse")
    model.cols = len(fields)
    for i, field in enumerate(fields):
        model.from_list(i, [row[field] for row in native], lname=field)
    return native


def _verify_calibration(spec, columns, expected, with_errors, indices, native, rendered_titles):
    books = list(op.pages("w"))
    graphs = list(op.pages("g"))
    if len(books) != 1 or len(graphs) != 1:
        raise RuntimeError("Expected one workbook and one graph after reopening")
    sheet = books[0][0]
    if sheet.rows != spec["rows"] or sheet.cols != len(columns):
        raise RuntimeError("The saved calibration table changed shape")
    for i, col in enumerate(columns):
        if sheet.to_list(i) != col:
            raise RuntimeError("Column {} changed after reopening".format(i + 1))
    model = books[0][1]
    if model.name != "OLS" or model.rows != len(native) or model.cols != 5:
        raise RuntimeError("Coefficient table changed shape")
    for i, field in enumerate(("series", "slope", "intercept", "r_squared", "rmse")):
        if model.to_list(i) != [row[field] for row in native]:
            raise RuntimeError("Saved OLS {} changed".format(field))
    saved = graph_info(graphs[0])
    if len(saved["layers"]) != 2:
        raise RuntimeError("Expected a calibration and a residual layer")
    pub.verify_title(graphs[0][0], "y", spec["ylabel"], rendered_titles["ylabel"])
    pub.verify_title(graphs[0][1], "x", spec["xlabel"], rendered_titles["xlabel"])
    pub.verify_title(graphs[0][1], "y", spec["residual_label"], rendered_titles["residual_label"])
    top, bottom = saved["layers"]
    if top["x"]["range"] != bottom["x"]["range"]:
        raise RuntimeError("Calibration and residual X ranges differ")
    if any(a["plots"] != b["plots"] for a, b in zip(expected["layers"], saved["layers"])):
        raise RuntimeError("Origin changed plot identities while saving")
    n = len(spec["y"])
    if len(top["plots"]) != (3 if with_errors else 2)*n or len(bottom["plots"]) != n+1:
        raise RuntimeError("Unexpected curve or error bar count")
    for i, pair in enumerate(indices):
        # 标定工作表是首张表，最多 18 列。核验 X 之外每个图元的实际数据集。
        bind = [(top, pair["fit_plot"], 1+n+len(spec["yerr"])+i),
                (top, pair["signal_plot"], 1+i),
                (bottom, pair["residual_plot"], 1+2*n+len(spec["yerr"])+i),
                (bottom, 1, len(columns)-1)]
        if with_errors:
            bind.append((top, pair["signal_plot"]+1, 1+n+i))
        for layer, index, column in bind:
            if layer["plots"][index-1]["name"] != books[0].name + "_" + chr(65+column):
                raise RuntimeError("Plot is linked to an unexpected worksheet column")
    style = spec.get("style", "publication")
    return {"native_ols": native, "verified_rows": sheet.rows, "verified_columns": sheet.cols,
            "series": indices, "zero_plot": 1, "shared_x_range": top["x"]["range"],
            "style_requested": style, "style_applied": style}


def draw_calibration(spec, columns):
    style = spec.get("style", "publication")
    pub_mode = style == "publication"
    n = len(spec["y"])
    errs = len(spec["yerr"])
    fit = 1 + n + errs
    resid = fit + n
    columns.append([0.0] * spec["rows"])
    names = ([spec["x"]] + spec["y"] + spec["yerr"] +
             [s + " fit" for s in spec["y"]] + [s + " residual" for s in spec["y"]] + ["Zero"])
    book = op.new_book("w")
    sheet = book[0]
    sheet.name = "Calibration"
    sheet.cols = len(columns)
    for i, (name, data) in enumerate(zip(names, columns)):
        axis = "X" if i == 0 else "Y"
        sheet.from_list(i, data, lname=name, axis=axis)

    # 先完成非加权回归，再标记误差列，避免自动选中相邻的 YErr 作为权重。
    native = _fit_with_origin(book, sheet, spec)
    if errs:
        sheet.cols_axis("E", n+1, n+errs)
    graph = op.new_graph(template="line")
    top = graph[0]
    bottom = graph.add_layer()
    _frame(top, 6, 48, pub_mode=pub_mode)
    _frame(bottom, 63, 22, pub_mode=pub_mode)
    colors = pub.colors[:4] if pub_mode else ("#1765A4", "#CA511C", "#00836D", "#7955A4")
    zero = bottom.add_plot(sheet, colx=0, coly=len(columns)-1, type="l")
    zero.color = pub.zero_color if pub_mode else "#737F8A"
    zero.set_cmd("-d 2", "-w 700")
    indices = []
    ylow, yhigh = math.inf, -math.inf
    for i, name in enumerate(spec["y"]):
        color = colors[i]
        line = top.add_plot(sheet, colx=0, coly=fit+i, type="l")
        line.color = color
        if pub_mode:
            line.set_cmd("-w 750")
        signal = top.add_plot(sheet, colx=0, coly=i+1, colyerr=n+i+1 if errs else -1, type="s")
        residual = bottom.add_plot(sheet, colx=0, coly=resid+i, type="s")
        for p in (signal, residual):
            p.color = color
            p.symbol_kind = (2, 1, 3, 5)[i]
            # 空心方块比第一组实心圆大一圈。相近或相同坐标仍能同时看到两组。
            p.symbol_interior = 3 if i % 2 else 0
            if i % 2:
                p.set_cmd("-kh 12")
            p.symbol_size = (5 if errs else 7) + 2 * (i % 2)
        indices.append({"series": name, "signal_plot": signal.index()+1, "fit_plot": line.index()+1,
                        "error_column": spec["yerr"][i] if errs else None, "residual_plot": residual.index()+1})
        for j, value in enumerate(columns[i+1]):
            delta = columns[n+i+1][j] if errs else 0
            ylow = min(ylow, value-delta, columns[fit+i][j])
            yhigh = max(yhigh, value+delta, columns[fit+i][j])

    start, end = min(columns[0]), max(columns[0])
    pad = (end - start) * 0.05
    xlim = (start-pad, end+pad, _limits(start, end, 7)[2])
    for layer in (top, bottom):
        layer.rescale()
        layer.set_xlim(*xlim)
    top_ylim = _limits(ylow, yhigh, 8, 0.115*n)
    if pub_mode and ylow >= 0.0 and top_ylim[0] < 0.0:
        top_ylim = (0.0, top_ylim[1], top_ylim[2])
    top.set_ylim(*top_ylim)
    rmax = max(abs(x) for col in columns[resid:resid+n] for x in col)
    bottom.set_ylim(*_limits(-rmax, rmax, 4))
    for layer in (top, bottom):
        layer.set_float("x.anchor", start)
    if top.label("xb") is not None:
        top.remove_label("xb")
    rendered_titles = {
        "xlabel": pub.text(spec["xlabel"]) if pub_mode else spec["xlabel"],
        "ylabel": pub.text(spec["ylabel"]) if pub_mode else spec["ylabel"],
        "residual_label": pub.text(spec["residual_label"]) if pub_mode else spec["residual_label"],
    }
    set_axis_text(top, "y", rendered_titles["ylabel"])
    set_axis_text(bottom, "x", rendered_titles["xlabel"])
    set_axis_text(bottom, "y", rendered_titles["residual_label"])
    if pub_mode:
        pub.axes(top, small=True, show_x_labels=False)
        pub.axes(bottom, small=True, show_x_labels=True)
        rendered_titles["ylabel"] = pub.capture_title(top, "y", spec["ylabel"], rendered_titles["ylabel"])
        rendered_titles["xlabel"] = pub.capture_title(bottom, "x", spec["xlabel"], rendered_titles["xlabel"])
        rendered_titles["residual_label"] = pub.capture_title(bottom, "y", spec["residual_label"], rendered_titles["residual_label"])
    else:
        top.lt_exec("layer.x.showLabels=0;")
        top.lt_exec("yl.font=font(Arial);")
        bottom.lt_exec("xb.font=font(Arial); yl.font=font(Arial);")
    if bottom.label("Legend") is not None:
        bottom.remove_label("Legend")
    top.lt_exec("legend -r;")
    legend = top.label("Legend")
    if legend is None:
        raise RuntimeError("Missing calibration legend")
    leg_lines = []
    for s in indices:
        if pub_mode:
            encoded = pub.text(s["series"])
            if encoded != s["series"]:
                leg_lines.append("\\l({}) {}".format(s["signal_plot"], encoded))
                continue
        leg_lines.append("\\l({0}) %({0},@L)".format(s["signal_plot"]))
    legend.text = "\n".join(leg_lines)
    if pub_mode:
        pub.legend(top, small=True, pos="tl")
    else:
        top.lt_exec("legend.font=font(Arial);")
    expected = graph_info(graph)
    def verify():
        return _verify_calibration(spec, columns, expected, bool(errs), indices, native, rendered_titles)
    bars = [(pair["signal_plot"]+1, columns[i+1], columns[n+i+1])
            for i, pair in enumerate(indices)] if errs else []
    export_graph(graph, verify=verify, intervals=(columns[0], bars) if bars else None)
