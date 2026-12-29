"""Read live Origin graph objects. Do not infer curves or labels from exported pixels."""
import math


def _axis_title(layer, axis, value):
    """通过图形对象赋值。LabTalk 只接收固定的对象名称。"""
    key = {"x": "xb", "y": "yl"}[axis]
    obj = layer.label(key)
    if obj is None:
        layer.lt_exec("label -" + key + " Title;")
        obj = layer.label(key)
    if obj is None:
        raise RuntimeError("Origin could not create axis title " + key)
    obj.text = value


def _axis_info(layer, axis):
    target = layer.axis(axis)
    limits = [float(value) for value in target.limits]
    if not all(math.isfinite(v) for v in limits):
        raise RuntimeError("Origin returned a non-finite axis limit")
    return {"title": target.title, "range": limits[:2], "step": limits[2]}


def _plot_info(plot, index):
    def optional(method):
        try:
            return getattr(plot.obj, method)()
        except (AttributeError, RuntimeError, TypeError):
            return None

    data = {"index": index, "name": optional("GetName")}
    try:
        data["color"] = "#{:02X}{:02X}{:02X}".format(*plot.color)
    except (AttributeError, RuntimeError, TypeError, ValueError):
        data["color"] = None
    return data


def _graph_info(graph):
    result = []
    for i, layer in enumerate(graph):
        plots = layer.plot_list()
        result.append({"layer": i + 1, "x": _axis_info(layer, "x"), "y": _axis_info(layer, "y"),
                       "plots": [_plot_info(p, j+1) for j, p in enumerate(plots)]})
    return {"name": graph.name, "layers": result}


def _project_graphs(op):
    """旧版或特殊图层缺少高层属性时仍允许读取工程结构。"""
    result = []
    for graph in op.pages("g"):
        try:
            result.append(_graph_info(graph))
        except Exception as exc:
            result.append({"name": graph.name, "layers": None, "unavailable": type(exc).__name__})
    return result
