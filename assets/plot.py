import json
import math


def draw_plot(spec, columns, keep):
    """从已验证的数值列生成可编辑的 Origin 图。"""
    book = op.new_book("w")
    sheet = book[0]
    sheet.cols = len(columns)
    names = [spec["x"], *spec["y"]]
    for index, values in enumerate(columns):
        sheet.from_list(index, values, lname=names[index], axis="Y" if index else "X")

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
    colors = ("#2367A2", "#CE5817", "#00826C", "#8A5199", "#AA3355", "#95731A")
    for index in range(1, len(columns)):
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
    gap = min(0.4, 0.055 + 0.05 * (len(columns) - 1))
    peak = max(max(values) for values in columns[1:])
    needed = low + (peak - low) / (1 - gap)
    if step > 0 and high < needed and math.isfinite(needed):
        layer.set_ylim(end=high + math.ceil((needed - high) / step) * step)
    layer.lt_exec('layer.x.label.font = font(Arial); layer.y.label.font = font(Arial);')
    layer.axis("x").title = spec["xlabel"]
    layer.axis("y").title = spec["ylabel"]
    layer.lt_exec("legend -r;")
    legend = layer.label("Legend")
    if legend is not None:
        legend.text = "\n".join(
            rf"\l({i}) %({i},@L)" for i in range(1, len(columns))
        )
    export_graph(gp, columns=columns, display=display)
