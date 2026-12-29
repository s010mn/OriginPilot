"""Only the runner and built-in plots' API, for embedded PyOrigin before 2021."""

from pathlib import Path


class _LegacyOrigin:
    def __init__(self):
        import PyOrigin
        self.po = PyOrigin
        self.lt_exec = PyOrigin.LT_execute
        self.lt_float = PyOrigin.LT_get_var
        self.save = PyOrigin.Save
        self.types = {"w": PyOrigin.PGTYPE_WKS, "g": PyOrigin.PGTYPE_GRAPH}

    def new(self):
        self.lt_exec("doc -s; doc -nt;")

    def open(self, path, *, readonly):
        if readonly is not True:
            raise ValueError("OriginPilot opens projects read-only")
        self.lt_exec("doc -s;")
        return self.po.Load(path, True)

    def pages(self, kind):
        pages = getattr(self.po, "GetPages", self.po.Pages)
        for page in pages():
            if page.GetType() == self.types[kind]:
                yield _LegacyPage(self.po, page, kind)

    def find_graph(self):
        page = self.po.ActivePage()
        if page is not None and page.GetType() == self.types["g"]:
            return _LegacyPage(self.po, page, "g")

    def new_book(self, kind):
        page = self.po.CreatePage(self.types[kind], "", "Origin", 1)
        return _LegacyPage(self.po, page, kind)

    def new_graph(self, template):
        page = self.po.CreatePage(self.types["g"], "", template, 1)
        return _LegacyPage(self.po, page, "g")


class _LegacyPage:
    def __init__(self, po, page, kind):
        if page is None:
            raise RuntimeError("PyOrigin could not create page")
        self.po, self.page = po, page
        self.name = page.GetName()
        self.wrap = _LegacySheet if kind == "w" else _LegacyLayer

    def __getitem__(self, index):
        layer = self.page.Layers(index)
        if layer is None:
            raise IndexError(index)
        return self.wrap(self.po, layer)

    def __iter__(self):
        for layer in self.page.GetLayers():
            yield self.wrap(self.po, layer)

    def add_sheet(self, name):
        return _LegacySheet(self.po, self.page.AddLayer(name))

    def activate(self):
        self.po.LT_execute(f"win -a {self.name};")

    def destroy(self):
        self.po.LT_execute(f"win -cd {self.name};")

    def save_fig(self, path, width):
        target = Path(path)
        fmt = target.suffix[1:]
        if fmt not in ("png", "pdf", "svg"):
            raise ValueError("Unsupported graph format")
        options = f"tr1.Unit:=2 tr1.Width:={int(width)}" if width else ""
        self.page.LT_execute(
            f'expgraph -sw type:={fmt} path:="{target.parent}" '
            f'filename:="{target.stem}" overwrite:=replace {options};'
        )


class _LegacySheet:
    def __init__(self, po, sheet):
        self.sheet = sheet

    name = property(lambda s: s.sheet.GetName(), lambda s, v: s.sheet.SetName(v))
    rows = property(lambda s: int(s.sheet.GetNumProp("maxrows")))
    cols = property(lambda s: s.sheet.GetColCount(), lambda s, v: s.sheet.SetColCount(v))

    def from_list(self, index, values, lname, axis):
        column = self.sheet.Columns(index)
        if column.SetData(values, 0) is False:
            raise RuntimeError(f"Could not write column {index}")
        column.SetLongName(lname)
        if self.sheet.SetColDesignations(axis, False, index, index) is False:
            raise RuntimeError(f"Could not designate column {index} as {axis}")

    def to_list(self, index):
        return list(self.sheet.Columns(index).GetData(0, -1))


class _LegacyText:
    def __init__(self, obj):
        self.obj = obj

    def set_text(self, value):
        self.obj.Text = value

    title = text = property(fset=set_text)


class _LegacyPlot:
    def __init__(self, layer, plot):
        self.layer = layer
        self.prefix = f"plot{plot.GetIndex() + 1}."

    def set_color(self, value):
        r, g, b = bytes.fromhex(value[1:])
        self.layer.LT_execute(f"layer.{self.prefix}color=color({r},{g},{b});")

    color = property(fset=set_color)
    symbol_kind = property(fset=lambda s, v: s.layer.SetNumProp(s.prefix + "symbol.kind", v))
    symbol_size = property(fset=lambda s, v: s.layer.SetNumProp(s.prefix + "symbol.size", v))


class _LegacyLayer:
    def __init__(self, po, layer):
        self.po, self.layer = po, layer
        self.lt_exec = layer.LT_execute
        self.get_float = layer.GetNumProp
        self.set_int = layer.SetNumProp

    def get_int(self, prop):
        return int(self.get_float(prop))

    def plot_list(self):
        return list(self.layer.GetDataPlots())

    def add_plot(self, sheet, coly, colx, type, colyerr=None):
        # Older PyOrigin builds accept DataRange but lack AddPlotFromString.
        data = self.po.NewDataRange()
        for axis, col in (("X", colx), ("Y", coly)):
            data.Add(axis, sheet.sheet, 0, col, -1, col)
        if colyerr is not None:
            data.Add("ED", sheet.sheet, 0, colyerr, -1, colyerr)
        plot_id = {"l": 200, "s": 201, "y": 202, "c": 203}[type]
        plot = self.layer.AddPlot(data, plot_id)
        if plot is not None:
            return _LegacyPlot(self.layer, plot)

    def group(self):
        self.lt_exec("layer -g;")

    def rescale(self):
        self.lt_exec("layer -a;")

    @property
    def xlim(self):
        return tuple(self.get_float("x." + key) for key in ("from", "to", "inc"))

    @property
    def ylim(self):
        return tuple(self.get_float("y." + key) for key in ("from", "to", "inc"))

    def set_ylim(self, end):
        self.layer.SetNumProp("y.to", end)

    def label(self, name):
        obj = self.layer.GraphObjects(name)
        if obj is not None:
            return _LegacyText(obj)

    def axis(self, axis):
        name = {"x": "xb", "y": "yl"}[axis]
        label = self.label(name)
        if label is None:
            self.lt_exec(f"label -{name} Title;")
            label = self.label(name)
        return label
