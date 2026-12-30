import json
import math


def draw_plot(spec, columns, keep):
    """从已验证的数值列生成可编辑的 Origin 图。"""
    requested = spec.get("style", "publication")
    explicit = bool(spec.get("style_explicit", False))
    fallback = None
    if requested == "publication" and pub.engine != "originpro":
        if explicit:
            pub.unsupported_style("Explicit publication style requires the originpro backend")
        applied = "classic"
        fallback = "pyorigin_backend"
    else:
        applied = requested
    pub_mode = applied == "publication"

    book = op.new_book("w")
    sheet = book[0]
    sheet.cols = len(columns)
    n = len(spec["y"])
    errors = spec.get("yerr", [])
    names = [spec["x"], *spec["y"], *errors]
    # PyOrigin 的 DataRange 会把独立误差列关联到左侧相邻 Y。按 X,Y1,E1,Y2,E2 写入，
    # 同时保留原始列序供逐点端帽检查使用。
    order = [0] + [col for i in range(1, n+1) for col in (i, n+i)] if errors else range(len(columns))
    table = [columns[i] for i in order]
    for index, source in enumerate(order):
        axis = "E" if source > n else ("Y" if source else "X")
        sheet.from_list(index, table[index], lname=names[source], axis=axis)

    display = None
    if keep is not None:
        sheet.name = "Raw"
        sheet = book.add_sheet("Display")
        sheet.cols = len(columns)
        display = [[col[i] for i in keep] for col in columns]
        for index, values in enumerate(display):
            sheet.from_list(index, values, lname=names[index], axis="Y" if index else "X")

    kind = spec["kind"]
    plot_type = {"line": "l", "scatter": "s", "line-symbol": "y", "column": "c"}[kind]
    gp = op.new_graph(template="column" if kind == "column" else "line")
    layer = gp[0]
    if errors:
        layer.set_int("unit", 1)
    colors = pub.colors if pub_mode else ("#2367A2", "#CE5817", "#00826C", "#8A5199", "#AA3355", "#95731A")
    markers = []
    curves = []
    for index in range(1, n+1):
        if errors:
            markers.append(len(layer.plot_list()) + 1)
            plot = layer.add_plot(sheet, coly=2*index-1, colx=0, colyerr=2*index, type=plot_type)
        else:
            markers.append(index)
            plot = layer.add_plot(sheet, coly=index, colx=0, type=plot_type)
        if plot is None:
            raise RuntimeError("Origin could not add series {}".format(index))
        curves.append(plot)
        if not (pub_mode and kind == "column"):
            plot.color = colors[(index - 1) % len(colors)]
        if pub_mode and kind in ("line", "line-symbol") and hasattr(plot, "set_cmd"):
            plot.set_cmd("-w 800")
        if kind in ("scatter", "line-symbol"):
            plot.symbol_kind = (2, 1, 3, 5, 4)[(index - 1) % 5]
            plot.symbol_size = 6 if pub_mode else 7
            if pub_mode:
                plot.symbol_interior = 3 if (index - 1) % 2 else 0

    if kind == "column" and len(columns) > 2:
        layer.group()
    if pub_mode and kind == "column":
        for i, curve in enumerate(curves):
            pub.column(layer, curve, index=i, total=n)
    layer.rescale()
    if pub_mode:
        if errors:
            y_min = min(y - err for i in range(1, n+1) for y, err in zip(columns[i], columns[n+i]))
            y_max = max(y + err for i in range(1, n+1) for y, err in zip(columns[i], columns[n+i]))
        else:
            y_min = min(min(values) for values in columns[1:])
            y_max = max(max(values) for values in columns[1:])
        pub.clamp_zero(
            layer,
            x=None if kind == "column" else (min(columns[0]), max(columns[0])),
            y=(y_min, y_max),
            column=(kind == "column"),
        )
    # 右上角的图例需要独立的纵向空间，尤其是末点接近最大值时。
    low, high, step = layer.ylim
    gap = min(0.4, 0.055 + 0.05 * n)
    if errors:
        peak = max(y + err for i in range(1, n+1) for y, err in zip(columns[i], columns[n+i]))
    else:
        peak = max(max(values) for values in columns[1:])
    needed = low + (peak - low) / (1 - gap)
    if step > 0 and high < needed and math.isfinite(needed):
        layer.set_ylim(end=high + math.ceil((needed - high) / step) * step)

    raw_x, raw_y = spec["xlabel"], spec["ylabel"]
    ren_x = pub.text(raw_x) if pub_mode else raw_x
    ren_y = pub.text(raw_y) if pub_mode else raw_y
    if not pub_mode:
        layer.lt_exec('layer.x.label.font = font(Arial); layer.y.label.font = font(Arial);')
    set_axis_text(layer, "x", ren_x)
    set_axis_text(layer, "y", ren_y)
    if pub_mode:
        pub.axes(layer, small=False, show_x_labels=True)
        exp_x = pub.capture_title(layer, "x", raw_x, ren_x)
        exp_y = pub.capture_title(layer, "y", raw_y, ren_y)
    else:
        exp_x, exp_y = ren_x, ren_y
    layer.lt_exec("legend -r;")
    legend = layer.label("Legend")
    if legend is not None:
        lines = []
        for slot, col_name in zip(markers, spec["y"]):
            if pub_mode:
                encoded = pub.text(col_name)
                if encoded != col_name:
                    lines.append("\\l({}) {}".format(slot, encoded))
                    continue
            lines.append("\\l({0}) %({0},@L)".format(slot))
        legend.text = "\n".join(lines)
        if pub_mode:
            pub.legend(layer, small=False, pos="tr")

    pub.record_style(requested, applied, fallback)

    def verify():
        info = {"style_requested": requested, "style_applied": applied}
        if fallback is not None:
            info["style_fallback"] = fallback
        if pub.engine == "originpro":
            saved = next(op.pages("g"))[0]
            pub.verify_title(saved, "x", raw_x, exp_x)
            pub.verify_title(saved, "y", raw_y, exp_y)
            info["titles_verified"] = True
        return info

    bars = [(markers[i]+1, columns[i+1], columns[n+i+1]) for i in range(n)] if errors else []
    export_graph(gp, columns=table, display=display, verify=verify,
                 intervals=(columns[0], bars) if bars else None)
