_COLORS = ("#125E99", "#C34B19", "#008579", "#7851A1", "#8B5A1C", "#AF3061")
_PLOT_TYPES = {
    "line": 200,
    "scatter": 201,
    "line-symbol": 202,
    "column": 203,
    "surface": 103,
    "contour": 226,
    "scatter3d": 240,
}
_SPATIAL = {"surface": "glcmap", "contour": "contour", "scatter3d": "gl3d"}


def _grid(x,y,z):
    xs,ys = sorted(set(x)),sorted(set(y))
    if min(len(xs),len(ys))<2 or len(xs)*len(ys)!=len(x):
        raise ValueError("Expected a rectangular grid, use scatter3d for scattered XYZ")
    for axis in (xs,ys):
        spacing = (axis[-1]-axis[0])/(len(axis)-1)
        if any(not math.isclose(q-p,spacing,rel_tol=1e-8,abs_tol=1e-10*spacing)
               for p,q in zip(axis,axis[1:])):
            raise ValueError("Matrix needs uniform grid spacing. No interpolation was requested.")
    points = dict(zip(zip(x,y),z))
    if len(points)!=len(x):
        raise ValueError("Duplicate coordinate in XYZ grid")
    return [[points[a,b] for a in xs] for b in ys], [xs[0],xs[-1],ys[0],ys[-1]]


def _spatial(layer,plot,tables,ztitle):
    source = plot["table"]
    sheet, data = tables.sheets[source],tables.data[source]
    kind = plot["kind"]
    xyz = [plot[k] for k in ("x","y","z")]
    grid = None
    if kind in ("surface","contour"):
        grid,mapping = _grid(*(data[k] for k in xyz))
        ms = op.new_sheet("m")
        ms.shape = len(grid),len(grid[0])
        ms.obj.MatrixObjects(0).SetData(grid)
        ms.obj.MatrixObjects(0).SetLongName(ztitle)
        ms.xymap = mapping
        curve = layer.add_mplot(ms, 0, type=_PLOT_TYPES[kind])
        grid = (grid, mapping)
    else:
        ix, iy, iz = (list(data).index(k) for k in xyz)
        sheet.cols_axis("Z", iz, iz)
        curve = layer.add_plot(sheet, colx=ix, coly=iy, colz=iz, type=_PLOT_TYPES[kind])
        if curve is not None:
            if plot["color"]:
                curve.color = plot["color"]
            if plot["size"]:
                curve.symbol_size = plot["size"]
    if curve is None:
        raise RuntimeError("Origin could not draw "+kind)
    layer.rescale()
    if grid is not None:
        op.set_lt_str("opScaleCaption",ztitle)
        layer.lt_exec("spectrum1.title$=opScaleCaption$;")
    elif layer.label("Legend") is not None:
        layer.remove_label("Legend")
    return grid


def _draw_series(layer,config,tables,pub_mode=False):
    signals, bars, xref = [], [], None
    colors = pub.colors if pub_mode else _COLORS
    total_bars = sum(1 for p in config["plots"] if p["kind"] == "column")
    bar_idx = 0
    for i,p in enumerate(config["plots"]):
        table, kind = p["table"],p["kind"]
        sheet,cols = tables.sheets[table],tables.data[table]
        idx = list(cols).index
        args = dict(colx=idx(p["x"]), coly=idx(p["y"]), type=_PLOT_TYPES[kind])
        if p["yerr"] is not None:
            x=cols[p["x"]]
            if xref is not None and x!=xref:
                raise ValueError("Use the same X observations for checked uncertainty series")
            xref=x
            args["colyerr"]=idx(p["yerr"])
        curve=layer.add_plot(sheet,**args)
        if curve is None:
            raise RuntimeError("Cannot plot {}.{}".format(table,p["y"]))
        if pub_mode and kind == "column":
            pub.column(layer, curve, index=bar_idx, total=total_bars, color=p["color"])
            bar_idx += 1
        else:
            curve.color=p["color"] or colors[i%len(colors)]
        if p["dashed"]:
            curve.set_cmd("-d 2")
            if pub_mode and kind in ("line", "line-symbol"):
                curve.set_cmd("-w 600")
        elif pub_mode and kind in ("line", "line-symbol"):
            curve.set_cmd("-w 750")
        if kind in ("scatter","line-symbol"):
            curve.symbol_kind=(2,1,3,5)[i%4]
            curve.symbol_size=p["size"] or 6
            curve.symbol_interior=3 if i%2 else 0
        raw_lbl = p["label"] if p["label"] is not None else p["y"]
        shown_lbl = pub.text(raw_lbl) if (pub_mode and raw_lbl) else raw_lbl
        signals.append((curve.index()+1, shown_lbl))
        if p["yerr"] is not None:
            bars.append((curve.index()+2,cols[p["y"]],cols[p["yerr"]]))
    if config["zero"]:
        first=config["plots"][0]
        table=first["table"]
        xcol=list(tables.data[table]).index(first["x"])
        zero_name="Zero_"+str(len(tables.data[table]))
        zero_col=tables.append(table,zero_name,[0.0]*len(tables.data[table][first["x"]]))
        ref = layer.add_plot(tables.sheets[table], colx=xcol, coly=zero_col, type=_PLOT_TYPES["line"])
        ref.color = pub.zero_color if pub_mode else "#718194"
        ref.set_cmd("-d 2")
    layer.rescale()
    if pub_mode:
        has_col = any(p["kind"] == "column" for p in config["plots"])
        all_col = all(p["kind"] == "column" for p in config["plots"])
        xs, ys = [], []
        for p in config["plots"]:
            cols = tables.data[p["table"]]
            xs.extend(cols[p["x"]])
            yvals = cols[p["y"]]
            if p["yerr"] is not None:
                evals = cols[p["yerr"]]
                ys.extend(yv - ev for yv, ev in zip(yvals, evals))
                ys.extend(yv + ev for yv, ev in zip(yvals, evals))
            else:
                ys.extend(yvals)
        if config["zero"]:
            ys.append(0.0)
        pub.clamp_zero(
            layer,
            x=(min(xs), max(xs)) if (xs and not has_col and config["xlim"] is None) else None,
            y=(min(ys), max(ys)) if (ys and config["ylim"] is None) else None,
            column=all_col,
        )
    if config["legend"] is None:
        want_legend = len(signals) > 1 or any(p["label"] for p in config["plots"])
    else:
        want_legend = config["legend"]
    has_annotate = any(p.get("annotate") is not None for p in config["plots"])
    if want_legend:
        layer.lt_exec("legend -r;")
        leg = layer.label("Legend")
        if leg is None:
            raise RuntimeError("Missing legend object")
        leg.text = "\n".join("\\l({}) {}".format(i, label) for i, label in signals if label)
        if not pub_mode:
            layer.lt_exec("legend.font=font(Arial);")
        if config["ylim"] is None:
            lo, hi, _ = layer.ylim
            headroom = min(0.6, len(signals) * 0.09)
            if has_annotate:
                headroom = max(headroom, 0.16)
            layer.set_ylim(end=hi + (hi - lo) * headroom)
    else:
        if layer.label("Legend") is not None:
            layer.remove_label("Legend")
        if config["ylim"] is None and has_annotate:
            lo, hi, _ = layer.ylim
            layer.set_ylim(end=hi + (hi - lo) * 0.16)
    return (xref, bars) if bars else None


def _layout(layer,i,total,columns,rect):
    if rect is None:
        cols = columns or 1
        rows = (total+cols-1)//cols
        width,height=100/cols,100/rows
        rect=(width*(i%cols)+min(15,0.23*width),height*(i//cols)+min(9,0.20*height),
              width-min(21,0.30*width),height-min(24,0.48*height))
    layer.set_int("unit",1)
    for prop,val in zip(("left","top","width","height"),rect):
        layer.set_float(prop,val)


def _decorate(layer,config,axes,shared,small,pub_mode=False):
    titles = {}
    for axis in axes:
        text=config[axis+"label"]
        if text is None:
            text=config["plots"][0][axis]
        rendered = pub.text(text) if (pub_mode and text) else text
        titles[axis] = (text, rendered)
        if text:
            set_axis_text(layer,axis,rendered)
        else:
            obj=layer.label({"x":"xb","y":"yl","z":"zb"}[axis])
            if obj is not None:
                layer.remove_label(obj)
        limits=shared if axis=="x" and shared else config[axis+"lim"]
        if limits is not None:
            layer.axis(axis).set_limits(*limits)
    show_x = config.get("show_x_labels") is not False
    if pub_mode:
        pub.axes(layer, small=small, show_x_labels=show_x)
        pub.legend(layer, small=small, pos="tr" if axes == "xy" else None)
        for axis in axes:
            raw_t, ren_t = titles[axis]
            if raw_t:
                titles[axis] = (raw_t, pub.capture_title(layer, axis, raw_t, ren_t))
    else:
        layer.lt_exec("layer.x.label.font=font(Arial); layer.y.label.font=font(Arial);")
        if axes == "xyz":
            layer.lt_exec("layer.z.label.font=font(Arial);")
        for label in ("xb", "yl", "zb", "zf", "Legend"):
            if layer.label(label) is not None:
                layer.lt_exec(label + ".font=font(Arial);")
                if axes == "xy" and small:
                    layer.lt_exec(label + ".fsize=13;")
        if axes == "xy" and small:
            layer.lt_exec("layer.x.label.pt=11;layer.y.label.pt=11;")
        if axes == "xy" and not show_x:
            layer.lt_exec("layer.x.showlabel=0; layer.x.showLabels=0;")
    leg = layer.label("Legend")
    if leg is not None and axes == "xy" and not pub_mode:
        x0, x1, _ = layer.xlim
        y0, y1, _ = layer.ylim
        leg.set_int("attach", 0)
        leg.set_int("background", 0)
        leg.set_float("x1", x0 + 0.69 * (x1 - x0))
        leg.set_float("y1", y1 - 0.03 * (y1 - y0))
    if config["title"]:
        lo, hi, _ = layer.xlim
        low, high, _ = layer.ylim
        panel_title = pub.text(config["title"]) if pub_mode else config["title"]
        y_off = (0.15 if small else 0.10) if pub_mode else 0.08
        x_off = 0.0 if pub_mode else 0.02
        title = layer.add_label(panel_title, lo + x_off * (hi - lo), high + y_off * (high - low))
        if title is None:
            raise RuntimeError("Cannot add panel title")
        font_expr = 'font("Times New Roman")' if pub_mode else "font(Arial)"
        title.set_int("font", op.lt_int(font_expr))
        title.set_int("fsize", 14 if small else 17)
    return titles


def _check_plot_binding(entry, expected_type, layer_num, slot_num):
    if not isinstance(entry.get("dataset"), str) or not entry["dataset"]:
        raise RuntimeError(
            "Reopened layer {} plot {} missing dataset binding".format(layer_num, slot_num)
        )
    if not isinstance(entry.get("ref"), str) or not entry["ref"]:
        raise RuntimeError(
            "Reopened layer {} plot {} missing range ref".format(layer_num, slot_num)
        )
    if expected_type is not None and entry.get("type_id") != expected_type:
        raise RuntimeError(
            "Reopened layer {} plot {} has type_id {}, expected {}".format(
                layer_num, slot_num, entry.get("type_id"), expected_type
            )
        )


def _verify_plot_types(layers, after):
    if len(after["layers"]) != len(layers):
        raise RuntimeError("Reopened layer count differs from manifest")
    for i, (config, reopened_layer) in enumerate(zip(layers, after["layers"])):
        plots = reopened_layer["plots"]
        slot = 0
        for p in config["plots"]:
            if slot >= len(plots):
                raise RuntimeError("Missing reopened plot in layer {}".format(i + 1))
            _check_plot_binding(plots[slot], _PLOT_TYPES[p["kind"]], i + 1, slot + 1)
            slot += 1
            if p["yerr"] is not None:
                if slot >= len(plots):
                    raise RuntimeError("Missing reopened error bar plot in layer {}".format(i + 1))
                _check_plot_binding(plots[slot], None, i + 1, slot + 1)
                slot += 1
        if config["zero"]:
            if slot >= len(plots):
                raise RuntimeError("Missing reopened zero reference plot in layer {}".format(i + 1))
            _check_plot_binding(plots[slot], _PLOT_TYPES["line"], i + 1, slot + 1)
            slot += 1
        if slot != len(plots):
            raise RuntimeError("Unexpected extra reopened plot in layer {}".format(i + 1))


def _compose(spec,inputs):
    tables=_Tables(inputs)
    for i,step in enumerate(spec["steps"]):
        try:
            tables.run(step)
        except Exception as ex:
            raise RuntimeError("steps[{}] {}: {}".format(i,step["name"],ex)) from ex
    layers=spec["layers"]
    kind=layers[0]["plots"][0]["kind"]
    spatial=kind in _SPATIAL
    style = spec.get("style") or ("classic" if spatial else "publication")
    pub_mode = (not spatial) and (style == "publication")
    graph=op.new_graph(template=_SPATIAL.get(kind,"line"))
    matrix,intervals=None,None
    expected_counts=[]
    for i,config in enumerate(layers):
        layer=graph.add_layer() if i else graph[0]
        if not spatial or config["rect"]:
            _layout(layer,i,len(layers),spec["columns"],config["rect"])
        if spatial:
            p=config["plots"][0]
            matrix=_spatial(layer,p,tables,config["zlabel"] or p["z"])
        else:
            found=_draw_series(layer,config,tables,pub_mode=pub_mode)
            if found:
                intervals=found
        count=len(config["plots"])+int(config["zero"])+sum(p["yerr"] is not None for p in config["plots"])
        if len(layer.plot_list())!=count:
            raise RuntimeError("Unexpected plot count for layer {}".format(i+1))
        expected_counts.append(count)
    groups={}
    for i,c in enumerate(layers):
        group="all" if spec["share_x"] else c.get("x_group")
        if group:
            groups.setdefault(group,[]).append(i)
    limits_by_layer={}
    for members in groups.values():
        explicit=next((layers[i]["xlim"] for i in members if layers[i]["xlim"]),None)
        bounds=explicit or [min(graph[i].xlim[0] for i in members),max(graph[i].xlim[1] for i in members)]
        limits_by_layer.update(dict.fromkeys(members,bounds))
    axes="xyz" if spatial and kind!="contour" else "xy"
    title_records = []
    for i,(layer,config) in enumerate(zip(graph,layers)):
        title_records.append(_decorate(layer,config,axes,limits_by_layer.get(i),len(layers)>1,pub_mode=pub_mode))
        for p in config["plots"]:
            if p.get("annotate") is None:
                continue
            data=tables.data[p["table"]]
            if len(data[p["x"]])>100:
                raise ValueError("Choose a smaller annotation table (at most 100 labels)")
            low,high,_=layer.ylim
            font_expr = 'font("Times New Roman")' if pub_mode else "font(Arial)"
            for x,y,v in zip(data[p["x"]],data[p["y"]],data[p["annotate"]]):
                note=layer.add_label(format(v,".6g"),x,y)
                note.set_float("x",x)
                note.set_float("y",y+(high-low)*0.095)
                note.set_int("font",op.lt_int(font_expr))
                note.set_int("fsize",12)

    def frame(g):
        return [[float(l.get_float(p)) for p in ("left","top","width","height")] for l in g]
    before_frames=frame(graph)
    before=graph_info(graph)
    def verify():
        books,graphs=list(op.pages("w")),list(op.pages("g"))
        if len(books)!=1 or len(graphs)!=1:
            raise RuntimeError("Unexpected book or graph after saving")
        checked=tables.check(books[0])
        saved=graphs[0]
        after=graph_info(saved)
        if [len(l.plot_list()) for l in saved]!=expected_counts or before!=after:
            raise RuntimeError("Plot data bindings, axis or color changed on reopen")
        _verify_plot_types(layers, after)
        frames=frame(saved)
        for i,config in enumerate(layers):
            rect=config["rect"] or before_frames[i]
            if any(abs(t-u)>0.05 for t,u in zip(rect,frames[i])):
                raise RuntimeError("Layer frame changed: {}".format(i+1))
            for a in axes:
                axis=saved[i].axis(a)
                if config[a+"label"] is not None:
                    raw_t, ren_t = title_records[i][a]
                    pub.verify_title(saved[i], a, raw_t, ren_t)
                limits=limits_by_layer.get(i,config["xlim"]) if a=="x" else config[a+"lim"]
                if limits and not all(math.isclose(t,u,abs_tol=1e-12) for t,u in zip(axis.limits,limits)):
                    raise RuntimeError("Axis limits changed: "+a)
        info={"tables":checked,"steps":tables.results,"frames":frames,"plot_counts":expected_counts,
              "x_groups":{k:limits_by_layer[v[0]] for k,v in groups.items()},
              "requested_kinds":[[p["kind"] for p in c["plots"]] for c in layers],
              "verified_plot_types":[[p.get("type_id") for p in layer["plots"]] for layer in after["layers"]],
              "style_requested":style,"style_applied":style}
        if matrix is not None:
            grid,mapping=matrix
            ms=next(op.pages("m"))[0]
            mobj=ms.obj.MatrixObjects(0)
            values=mobj.GetData()
            if [list(r) for r in values]!=grid or not all(math.isclose(a,b,abs_tol=1e-12) for a,b in zip(ms.xymap,mapping)):
                raise RuntimeError("Reopened matrix values or coordinates differ")
            expected_ztitle=layers[0]["zlabel"] or layers[0]["plots"][0]["z"]
            long_name=mobj.GetLongName()
            if long_name!=expected_ztitle:
                raise RuntimeError("Reopened matrix long name differs from expected Z title")
            if saved[0].label("spectrum1") is None:
                raise RuntimeError("Color scale object did not survive saving")
            info["matrix"]={"rows":len(grid),"columns":len(grid[0]),"xy":mapping,
                            "long_name":long_name,"has_color_scale":True}
        if spatial:
            src=layers[0]["plots"][0]
            values=tables.data[src["table"]]
            z=values[src["z"]]
            info["xyz"]={k:[values[src[a]][idx] for a in ("x","y","z")]
                         for k,idx in (("minimum",z.index(min(z))),("maximum",z.index(max(z))))}
        if axes=="xyz":
            zfront=saved[0].label("zf")
            if zfront is not None and zfront.text!=saved[0].axis("z").title:
                raise RuntimeError("Front and back Z axis titles disagree")
            info["z"]={"title":saved[0].axis("z").title,"limits":list(saved[0].zlim)}
        return info
    export_graph(graph,verify=verify,intervals=intervals)
