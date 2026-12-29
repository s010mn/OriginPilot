import json
import math


def _smooth(values, width):
    if width < 2:
        return list(values)
    if width > len(values):
        raise ValueError("Smoothing window exceeds the data length")
    half = width // 2
    result = []
    for j in range(len(values)):
        first, last = max(0, j-half), min(len(values), j+half+1)
        result.append(math.fsum(values[first:last]) / (last-first))
    return result


def _transform(step, data):
    values = data[step["y"]]
    if step["subtract"] is not None:
        values = [a-b for a,b in zip(values, data[step["subtract"]])]
    scale = step["scale"] if step["scale"] is not None else 1.0
    offset = step["offset"] or 0.0
    return _smooth([v*scale+offset for v in values], step["smooth"])


def _native_fit(step, sheet, data):
    x, y = data[step["x"]], data[step["y"]]
    if len(x)<3 or min(x)==max(x) or min(y)==max(y):
        raise ValueError("Fit needs at least 3 observations and varying X and Y")
    names = list(data)
    ix, iy = names.index(step["x"]), names.index(step["y"])
    model = op.NLFit(step["model"])
    model.set_data(sheet, ix, iy)
    for k,v in step["initial"].items():
        model.set_param(k, v)
    for k,v in step["fixed"].items():
        model.fix_param(k, v)
    for k,v in step["lower"].items():
        model.set_lbound(k, ">=", v)
    for k,v in step["upper"].items():
        model.set_ubound(k, "<=", v)
    model.fit()
    dest = len(names)
    sheet.cols = dest+1
    # fit() reads the current fit session. nlend in result() releases it.
    sheet.lt_exec("col({})=fit(col({}));".format(dest+1, ix+1))
    prediction = sheet.to_list(dest)
    tree = model.result()
    if int(tree.get("fitstatus",0)) not in (100,101) or tree.get("pts")!=len(x):
        raise RuntimeError("Unsuccessful Origin NLFit or dropped observations: status {}".format(tree.get("fitstatus")))
    if len(prediction)!=len(x) or not all(math.isfinite(v) for v in prediction):
        raise RuntimeError("Missing fitted predictions")
    residual = [v-p for v,p in zip(y,prediction)]
    sse = math.fsum(v*v for v in residual)
    mean = math.fsum(y)/len(y)
    total = math.fsum((v-mean)**2 for v in y)
    if not math.isclose(sse,tree["ssr"],abs_tol=1e-11*total,rel_tol=1e-7):
        raise RuntimeError("Origin predictions disagree with the reported residual sum of squares")
    params = {k:float(tree[k]) for k in tree if "n_"+k in tree}
    if not params or not all(math.isfinite(v) for v in params.values()):
        raise RuntimeError("Missing or non-finite fit parameters")
    for group in ("initial","fixed","lower","upper"):
        unknown = set(step[group])-set(params)
        if unknown:
            raise ValueError("Unknown model parameters {}. Available: {}".format(sorted(unknown), list(params)))
    for k,v in step["fixed"].items():
        if not math.isclose(params[k],v,rel_tol=1e-9,abs_tol=1e-12) or not tree["f_"+k]:
            raise RuntimeError("Origin did not hold "+k+" fixed")
    for k,v in params.items():
        if not step["lower"].get(k,-math.inf) <= v <= step["upper"].get(k,math.inf):
            raise RuntimeError("Origin did not retain bounds for "+k)
    stats = {"r_squared":1-sse/total, "rmse":math.sqrt(sse/len(y)), "sse":sse}
    info = dict(stats,model=tree["func"],parameters=params,points=len(y),
                status=int(tree["fitstatus"]),iterations=int(tree["niter"]))
    summary = {"param_"+k:[v] for k,v in params.items()}
    summary.update({k:[v] for k,v in stats.items()})
    return prediction,residual,summary,info


class _Tables:
    def __init__(self, inputs):
        self.book = op.new_book("w")
        self.sheets, self.data, self.results = {}, {}, {}
        for name,columns in inputs.items():
            self.add(name,dict(columns))

    def add(self, name, columns):
        if name in self.sheets or not columns:
            raise ValueError("Missing or duplicate table "+name)
        sheet = self.book.add_sheet(name) if self.sheets else self.book[0]
        sheet.name = name
        self.sheets[name] = sheet
        self.data[name] = {}
        sheet.cols = len(columns)
        for key, values in columns.items():
            self.append(name,key,values)

    def append(self,name,key,values):
        data = self.data[name]
        if key in data or not values or (data and len(values)!=len(next(iter(data.values())))):
            raise ValueError("Unexpected size or duplicate column "+key)
        if not all(math.isfinite(v) for v in values):
            raise ValueError("Non-finite result in "+key)
        self.sheets[name].from_list(len(data),values,lname=key,axis="Y" if data else "X")
        data[key] = values
        return len(data)-1

    def run(self, step):
        op_name, name, source = step["op"],step["name"],step["table"]
        cols = self.data[source]
        if op_name=="transform":
            self.append(source,name,_transform(step,cols))
            self.results[name] = {"rows":len(cols[name])}
        elif op_name=="fit":
            fitted,residual,params,info = _native_fit(step,self.sheets[source],cols)
            self.append(source,name+"_fit",fitted)
            self.append(source,name+"_residual",residual)
            self.add(name,params)
            self.results[name] = info
        elif op_name=="peaks":
            derived,summary,info = _analyze_peaks(step,cols,_smooth)
            for suffix,values in derived.items():
                self.append(source,name+"_"+suffix,values)
            self.add(name,summary)
            self.results[name] = info
        else:
            raise ValueError("Unknown operation "+op_name)

    def check(self, book):
        checked = {}
        sheets = list(book)
        if len(sheets)!=len(self.data):
            raise RuntimeError("Changed worksheet count")
        for sheet,(name,columns) in zip(sheets,self.data.items()):
            rows = len(next(iter(columns.values())))
            if sheet.name!=name or sheet.rows!=rows or sheet.cols!=len(columns):
                raise RuntimeError("Saved worksheet name or dimensions changed: "+name)
            for j,(key,values) in enumerate(columns.items()):
                if sheet.to_list(j)!=values or sheet.get_label(j,"L")!=key:
                    raise RuntimeError("Saved worksheet column changed: "+name+"."+key)
            checked[name] = {"rows":rows,"columns":list(columns)}
        return checked
