"""Modify an isolated project copy and compare live objects again after save."""
import hashlib
import json
import math


def _sheets():
    """逐列摘要仅在内存中比较，不将单元格数据写入回执。"""
    stamps = {}
    for book in op.pages("w"):
        for sheet in book:
            digest = hashlib.sha256()
            for index in range(sheet.cols):
                values = sheet.to_list(index)
                digest.update(json.dumps(values, separators=(",", ":")).encode())
            stamps[(book.name, sheet.name)] = (sheet.rows, sheet.cols, digest.digest())
    return stamps


def _target(spec):
    graphs = list(op.pages("g"))
    if spec["graph"] is not None:
        graphs = [g for g in graphs if g.name == spec["graph"]]
    if len(graphs) != 1:
        raise LookupError("Choose one existing graph by short name using --graph")
    layers = list(graphs[0])
    if spec["layer"] > len(layers):
        raise LookupError(f"Graph {graphs[0].name} has {len(layers)} layer(s)")
    return graphs[0], layers[spec["layer"]-1]


def _confirm(spec, graph):
    info = graph_info(graph)["layers"][spec["layer"]-1]
    for axis in ("x", "y"):
        title = spec[axis+"label"]
        limits = spec[axis+"lim"]
        if title is not None and info[axis]["title"] != title:
            raise RuntimeError("Origin did not retain the requested " + axis + " title")
        if limits is not None:
            for value, target in zip(info[axis]["range"], limits):
                if not math.isclose(value, target, rel_tol=1e-12, abs_tol=0):
                    raise RuntimeError("Origin did not retain the requested " + axis + " limits")
    if spec["plot"] is not None:
        if info["plots"][spec["plot"]-1]["color"] != spec["color"].upper():
            raise RuntimeError("Origin did not retain the requested plot color")
    return info


def _snapshot():
    return {g.name: graph_info(g)["layers"] for g in op.pages("g")}


def revise(path, spec):
    if not op.open(path, readonly=True):
        raise RuntimeError("Cannot load project copy read-only")
    graph, layer = _target(spec)
    graph.activate()
    before = _snapshot()
    sheets = _sheets()
    graph_name = graph.name
    index = spec["layer"]-1
    if spec["plot"] is not None:
        plots = layer.plot_list()
        if spec["plot"] > len(plots):
            raise LookupError(f"Selected layer has {len(plots)} plot(s)")
        plots[spec["plot"]-1].color = spec["color"]
    for axis in ("x", "y"):
        if spec[axis+"label"] is not None:
            set_axis_text(layer, axis, spec[axis+"label"])
        limits = spec[axis+"lim"]
        if limits is not None:
            if layer.axis(axis).scale != 1:
                raise ValueError("Range edits currently require linear axes")
            layer.axis(axis).set_limits(*limits)
    _confirm(spec, graph)

    def verify():
        saved, _ = _target(spec)
        after = _snapshot()
        current = _confirm(spec, saved)
        if sheets != _sheets():
            raise RuntimeError("Worksheet data changed during the edit")
        # 检查未指定的轴、图层和绘图对象。轴同步或成组控制引起联动时拒绝发布。
        expected = before[graph_name][index]
        report = {"graph": graph_name, "layer": index+1, "worksheets_checked": len(sheets),
                  "source_sha256": spec["source_sha256"]}
        for key in ("x", "y"):
            if spec[key+"label"] is not None:
                report[key+"label"] = [expected[key]["title"], current[key]["title"]]
                expected[key]["title"] = current[key]["title"]
            if spec[key+"lim"] is not None:
                report[key+"lim"] = [expected[key]["range"], current[key]["range"]]
                for attr in ("range", "step"):
                    expected[key][attr] = current[key][attr]
        if spec["plot"] is not None:
            j = spec["plot"]-1
            report["color"] = [expected["plots"][j]["color"], current["plots"][j]["color"]]
            expected["plots"][j]["color"] = current["plots"][j]["color"]
        if before != after:
            raise RuntimeError("Unrequested axis or plot change detected. Check linked axes and plot groups.")
        return report

    export_graph(graph, verify=verify)
