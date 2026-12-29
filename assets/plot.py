import json
import math


def draw_plot(spec, columns, keep):
    """从已验证的数值列生成可编辑的 Origin 图。"""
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
    colors = ("#2367A2", "#CE5817", "#00826C", "#8A5199", "#AA3355", "#95731A")
    markers = []
    for index in range(1, n+1):
        if errors:
            markers.append(len(layer.plot_list()) + 1)
            plot = layer.add_plot(sheet, coly=2*index-1, colx=0, colyerr=2*index, type=plot_type)
        else:
            markers.append(index)
            plot = layer.add_plot(sheet, coly=index, colx=0, type=plot_type)
        if plot is None:
            raise RuntimeError(f"Origin could not add series {index}")
        plot.color = colors[(index - 1) % len(colors)]
        if kind in ("scatter", "line-symbol"):
            plot.symbol_kind = (2, 1, 3, 5, 4)[(index - 1) % 5]
            plot.symbol_size = 7

    if kind == "column" and len(columns) > 2:
        layer.group()
    layer.rescale()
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
    layer.lt_exec('layer.x.label.font = font(Arial); layer.y.label.font = font(Arial);')
    set_axis_text(layer, "x", spec["xlabel"])
    set_axis_text(layer, "y", spec["ylabel"])
    layer.lt_exec("legend -r;")
    legend = layer.label("Legend")
    if legend is not None:
        legend.text = "\n".join(
            rf"\l({i}) %({i},@L)" for i in markers
        )
    bars = [(markers[i]+1, columns[i+1], columns[n+i+1]) for i in range(n)] if errors else []
    export_graph(gp, columns=table, display=display,
                 intervals=(columns[0], bars) if bars else None)
