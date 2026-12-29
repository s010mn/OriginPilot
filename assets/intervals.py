"""Check Origin's linear Y-error endpoints in the exported first layer."""
import math
import xml.etree.ElementTree as ET


def _interval_caps(svg_path, plots):
    """Stream the viewBox and scoped cap centers, retaining only open XML ancestors."""
    svg = "{http://www.w3.org/2000/svg}"
    scope = "{http://www.originlab.com/namespaces/olab}scope"
    stack, masks = [], {}
    with open(svg_path, "rb") as source:
        for event, node in ET.iterparse(source, ("start", "end")):
            if event == "start":
                if not stack:
                    if node.tag != svg + "svg":
                        raise RuntimeError("Expected an Origin SVG")
                    box = tuple(map(float, node.attrib["viewBox"].replace(",", " ").split()))
                    yield box
                if len(stack) > 64 or node.tag == svg + "style":
                    raise RuntimeError("Unsupported SVG structure or stylesheet")
                stack.append(node)
                continue

            stack.pop()
            if node.tag == svg + "mask":
                if len(masks) >= 64 or len(node) != 1 or node[0].tag != svg + "rect":
                    raise RuntimeError("Unsupported SVG mask")
                rect = node[0].attrib
                if rect.get("fill") != "white" or set(rect) != {"x", "y", "width", "height", "fill"}:
                    raise RuntimeError("Unsupported SVG mask rectangle")
                masks["url(#{})".format(node.attrib["id"])] = tuple(
                    float(rect[k]) for k in ("x", "y", "width", "height"))
            plot = plots.get(node.get(scope))
            if plot is not None:
                if node.tag != svg + "polyline" or any(p.tag != svg + "g" for p in stack[1:]):
                    raise RuntimeError("Unsupported SVG error plot geometry")
                x1, y1, x2, y2 = map(float, node.attrib["points"].replace(",", " ").split())
                if x1 != x2:
                    if y1 != y2 or not all(map(math.isfinite, (x1, x2, y1))):
                        raise RuntimeError("Malformed SVG error cap")
                    for parent in stack + [node]:
                        style = dict(parent.attrib)
                        for prop in parent.get("style", "").lower().split(";"):
                            if prop.strip():
                                key, value = prop.split(":", 1)
                                style[key.strip()] = value.strip()
                        if (any(k in style for k in ("transform", "clip-path", "filter", "stroke-dasharray"))
                                or style.get("visibility", "visible") != "visible"
                                or style.get("display") == "none"
                                or not all(0 < float(style.get(k, 1)) <= 1
                                           for k in ("opacity", "stroke-opacity"))):
                            raise RuntimeError("Hidden or unsupported SVG error cap")
                        if "mask" in style:
                            left, top, w, h = masks[style["mask"]]
                            if not (left <= (x1+x2)/2 <= left+w and top <= y1 <= top+h):
                                raise RuntimeError("Clipped SVG error cap")
                    if (style.get("stroke", "none") in ("none", "transparent", "white", "#fff", "#ffffff")
                            or not float(style.get("stroke-width", 1)) > 0):
                        raise RuntimeError("Invisible SVG error cap")
                    yield plot, (x1+x2)/2, y1
            if stack and stack[-1].tag != svg + "mask":
                stack[-1].remove(node)


def _verify_intervals(svg_path, layer, x, series):
    """Check each +/- pair in Origin's row order, including repeated observations."""
    try:
        plots = {"Layer0.Plot{}".format(i-1): i for i, _, _ in series}
        data = {i: (y, u) for i, y, u in series}
        if (not len(x) or not data or len(data) != len(series)
                or any(i < 1 or len(y) != len(x) or len(u) != len(x) for i, y, u in series)):
            raise RuntimeError("Invalid error plot series")
        caps = _interval_caps(svg_path, plots)
        ox, oy, w, h = next(caps)
        left, top, width, height = (layer.get_float(k)/100 for k in ("left", "top", "width", "height"))
        xmin, xmax, _ = layer.xlim
        ymin, ymax, _ = layer.ylim
        if (not all(map(math.isfinite, (ox, oy, w, h, left, top, width, height, xmin, xmax, ymin, ymax)))
                or min(w, h, width, height, xmax-xmin, ymax-ymin) <= 0):
            raise RuntimeError("Invalid SVG or layer bounds")
        sx, sy = w*width/(xmax-xmin), h*height/(ymax-ymin)
        count = dict.fromkeys(data, 0)
        upper = {}
        worst, tiny = 0.0, 0
        for plot, cx, cy in caps:
            row, lower = divmod(count[plot], 2)
            if row >= len(x):
                raise RuntimeError(f"Extra SVG error cap in plot {plot}")
            y, u = data[plot]
            delta = u[row]
            px = ox + w*left + (x[row]-xmin)*sx
            py = oy + h*top + (ymax-y[row] + (delta if lower else -delta))*sy
            deviation = max(abs(px-cx), abs(py-cy))
            # Origin rounds the layer frame and points onto the SVG integer grid.
            if (not (delta > 0 and math.isfinite(px) and math.isfinite(py) and deviation <= 1.0)
                    or not (ox <= cx <= ox+w and oy <= cy <= oy+h)):
                raise RuntimeError(f"Wrong SVG error cap in plot {plot}, row {row+1}")
            if lower:
                ux, uy = upper[plot]
                if cx != ux or cy < uy or (cy == uy and 2*delta*sy >= 1):
                    raise RuntimeError(f"Invalid SVG error pair in plot {plot}, row {row+1}")
                tiny += int(delta*sy < 1)
            else:
                upper[plot] = cx, cy
            count[plot] += 1
            worst = max(worst, deviation)
        for plot, n in count.items():
            if n != 2*len(x):
                raise RuntimeError(f"Missing SVG error caps in plot {plot}: {n} of {2*len(x)}")
        return {"series": len(data), "intervals": len(x)*len(data), "caps": sum(count.values()),
                "max_deviation_svg": worst, "subpixel_intervals": tiny}
    except (ET.ParseError, OSError, ValueError, KeyError, TypeError, StopIteration, OverflowError) as exc:
        raise RuntimeError("Unsupported SVG or error bar data: {}".format(exc)) from exc
