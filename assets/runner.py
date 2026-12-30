import ast
import hashlib
import sys
import json
import os
import traceback

from pathlib import Path

JOB_PATH = __JOB_JSON__

BANNED = set(__MODULES__)
BANNED_CALLS = {"__import__", "eval", "exec", "compile", "breakpoint"}
BANNED_OS_ATTRS = {"system", "popen", "startfile", "remove", "unlink", "rmdir", "spawnl", "spawnv", "execv"}
BANNED_LT = ("run -py", "run -e", "run -o", "py.", "system ")


def _count_windows(op):
    try:
        op.lt_exec("o27wcnt = 0; doc -e O { o27wcnt = o27wcnt + 1; };")
        val = int(round(op.lt_float("o27wcnt")))
        op.lt_exec("del -v o27wcnt;")
        return val
    except Exception:
        return None


def _check_ast(src, filename):
    try:
        tree = ast.parse(src, filename=filename)
    except SyntaxError as exc:
        return ("python_syntax", str(exc), exc.lineno, exc.offset)

    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for alias in node.names:
                root = (alias.name or "").split(".")[0].lower()
                if root in BANNED:
                    return ("forbidden_import", f"forbidden import '{alias.name}'", node.lineno, node.col_offset + 1)
        elif isinstance(node, ast.ImportFrom):
            root = (node.module or "").split(".")[0].lower()
            if root in BANNED:
                return ("forbidden_import", f"forbidden from-import '{node.module}'", node.lineno, node.col_offset + 1)
        elif isinstance(node, ast.Call):
            if isinstance(node.func, ast.Name) and node.func.id in BANNED_CALLS:
                return ("forbidden_call", f"forbidden call '{node.func.id}'", node.lineno, node.col_offset + 1)
            if isinstance(node.func, ast.Attribute):
                if node.func.attr in BANNED_OS_ATTRS and isinstance(node.func.value, ast.Name) and node.func.value.id == "os":
                    return ("forbidden_call", f"forbidden call 'os.{node.func.attr}'", node.lineno, node.col_offset + 1)
                if node.func.attr == "lt_exec" and node.args:
                    literal = getattr(node.args[0], "value", getattr(node.args[0], "s", None))
                    if not isinstance(literal, str):
                        continue
                    low = literal.lower()
                    for pat in BANNED_LT:
                        if pat in low:
                            return ("forbidden_lt", f"forbidden LabTalk verb '{pat}' inside lt_exec", node.lineno, node.col_offset + 1)
    return None


def _collect_layer_frames(op):
    frames = []
    try:
        gp = op.find_graph()
        if gp is None:
            return frames
        idx = 0
        while idx < 32:
            try:
                gl = gp[idx]
            except Exception:
                break
            if gl is None:
                break
            try:
                orig_unit = gl.get_int("unit")
                if orig_unit != 1:
                    gl.set_int("unit", 1)
                left = float(gl.get_float("left"))
                top = float(gl.get_float("top"))
                width = float(gl.get_float("width"))
                height = float(gl.get_float("height"))
                if orig_unit != 1:
                    gl.set_int("unit", orig_unit)
                frames.append([float(idx + 1), left, top, left + width, top + height])
            except Exception:
                pass
            idx += 1
    except Exception:
        pass
    return frames


def _write_receipt(path, payload):
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8", newline="\n") as fh:
        json.dump(payload, fh, ensure_ascii=False)
    os.replace(tmp, path)


def _backend(request, rec):
    import PyOrigin
    version = float(PyOrigin.LT_get_var("@V"))
    rec["origin_version"] = version
    rec["python"] = sys.version.split()[0]
    if not version >= 9.7:
        rec["error_code"] = "unsupported_origin"
        raise RuntimeError("Origin 2020 or later is required (registered COM server @V < 9.7)")
    rec["compatibility"] = "tested-family" if 10.4 <= version < 10.5 else "unverified"
    if request == "originpro" or (request == "auto" and version >= 9.8):
        try:
            import originpro
            for attr in ("new", "open", "pages", "new_book", "new_graph", "save", "find_graph", "lt_exec", "lt_float"):
                if not callable(getattr(originpro, attr, None)):
                    raise ImportError("originpro lacks " + attr)
        except ImportError:
            if request == "originpro":
                rec["error_code"] = "engine_unavailable"
                raise
        else:
            rec["engine"] = "originpro"
            return originpro
    rec["engine"] = "pyorigin"
    return _LegacyOrigin()


def _render(job, rec, reset):
    run_id = job["run_id"]
    script_path = job["script_file"]
    out_dir = job["out_dir"]
    base_name = job["base_name"]

    rec.update({
        "run_id": run_id,
        "ok": False,
        "error_code": None,
        "error_message": None,
        "line": None,
        "column": None,
        "traceback": None,
        "graph": None,
        "windows_before": None,
        "windows_clean": None,
        "windows_after": None,
        "layer_frames_pct": [],
    })

    rec["pid"] = os.getpid()
    if rec["pid"] in job["desktop_pids"]:
        rec.update(error_code="desktop_refused", error_message="Refusing to run in a pre-existing Origin process")
        return

    rec["private_instance"] = True

    def checkpoint(phase):
        owner = str(Path(job["receipt_path"]).with_suffix(".owner"))
        _write_receipt(owner, dict(run_id=run_id, pid=rec["pid"], private_instance=True, phase=phase))

    checkpoint("prepare")
    if job.get("source_file"):
        data = Path(job["source_file"]).read_bytes()
        if hashlib.sha256(data).hexdigest() != job["source_sha256"]:
            raise RuntimeError("Prepared input changed before rendering")
        src = data.decode("utf-8")
        del data
    else:
        src = job["source"]
    bad = _check_ast(src, script_path)
    if bad is not None:
        rec["error_code"], rec["error_message"], rec["line"], rec["column"] = bad
        return


    expected = expected_display = verify_saved = None

    def export_graph(gp, width=2400, *, columns=None, display=None, verify=None, intervals=None):
        nonlocal expected, expected_display, verify_saved
        verify_saved = verify
        expected, expected_display = columns, display
        checkpoint("save")
        gp.activate()
        if rec.get("engine") == "originpro":
            try:
                leg_check = _check_legends_inside(gp)
                if leg_check is not None:
                    rec.setdefault("verification", {}).update(leg_check)
            except Exception:
                pass
        stem = Path(out_dir) / base_name
        if not op.save(str(stem) + ".opju"):
            raise RuntimeError("op.save failed")
        for ext in ("png", "pdf", "svg"):
            path = str(stem) + "." + ext
            checkpoint("export_" + ext)
            gp.save_fig(path, width=width if ext == "png" else 0)
            if not Path(path).is_file():
                raise RuntimeError(f"Origin did not export {ext}")
        if intervals is not None:
            rec["error_code"] = "verification_failed"
            rec.setdefault("verification", {})["error_bars"] = _verify_intervals(
                str(stem) + ".svg", gp[0], *intervals
            )
            rec["error_code"] = None

    def describe_project():
        rec["sheets"] = [
            dict(book=book.name, sheet=ws.name, rows=ws.rows, columns=ws.cols)
            for book in op.pages("w") for ws in book
        ]
        rec["plot_counts"] = [len(layer.plot_list()) for g in op.pages("g") for layer in g]

    try:
        op = _backend(job["engine"], rec)
        if script_path == "<figure>" and rec["engine"] != "originpro":
            rec["error_code"] = "engine_unavailable"
            raise RuntimeError("This operation needs the originpro package")
        if reset:
            op.new()
        rec["windows_before"] = _count_windows(op)
        if reset and rec["windows_before"] == 1:
            books = list(op.pages("w"))
            if len(books) == 1 and all(sheet.rows == 0 for sheet in books[0]):
                books[0].destroy()
            del books
        rec["windows_clean"] = _count_windows(op)
        if reset and rec["windows_clean"] != 0:
            raise RuntimeError("Origin did not provide an empty project between jobs")
        if job["probe"]:
            if job["project"]:
                checkpoint("inspect")
                if not op.open(job["project"], readonly=True):
                    raise RuntimeError("Origin could not open this project")
                describe_project()
                rec["graphs"] = _project_graphs(op)
                if job.get("sample_rows"):
                    if rec["engine"] != "originpro":
                        rec["error_code"] = "engine_unavailable"
                        raise RuntimeError("Cell readback requires originpro")
                    rec["verification"] = _sample_tables(op, job["sample_rows"])
            rec["ok"] = True
            return

        if not Path(out_dir).is_dir():
            raise RuntimeError("Export staging directory is gone")
        os.environ["ORIGIN2027_DEST_DIR"] = job["destination"]
        os.environ["ORIGIN2027_OUT_DIR"] = out_dir
        os.environ["ORIGIN2027_BASE_NAME"] = base_name

        ns = {
            "__name__": "__main__",
            "__file__": script_path,
            "op": op,
            "pub": _PubHelper(op, rec),
            "graph_info": _graph_info,
            "set_axis_text": _axis_title,
            "export_graph": export_graph,
            "ORIGIN2027_OUT_DIR": out_dir,
            "ORIGIN2027_DEST_DIR": job["destination"],
            "ORIGIN2027_BASE_NAME": base_name,
        }
        compiled = compile(src, script_path, "exec")
        checkpoint("render")
        exec(compiled, ns, ns)

        rec["windows_after"] = _count_windows(op)
        try:
            gname = op.find_graph().name
            rec["graph"] = gname or None
        except Exception:
            rec["graph"] = None
        rec["layer_frames_pct"] = _collect_layer_frames(op)
        project = Path(out_dir) / (base_name + ".opju")
        if project.is_file():
            checkpoint("reopen")
            if not op.open(str(project), readonly=True):
                raise RuntimeError("Origin could not reopen the exported OPJU")
            checkpoint("verify")
            rec["reopened"] = _count_windows(op)
            describe_project()
            rec["graphs"] = _project_graphs(op)
            if verify_saved is not None:
                rec["error_code"] = "verification_failed"
                rec.setdefault("verification", {}).update(verify_saved())
                rec["verified_rows"] = rec["verification"].get("verified_rows")
                rec["error_code"] = None
            if expected is not None:
                book = next(op.pages("w"))
                ws = book[0]
                if rec["plot_counts"] != [len(expected) - 1]:
                    raise RuntimeError("Curve count changed after reopening the OPJU")
                for i, column in enumerate(expected):
                    if ws.to_list(i) != column:
                        raise RuntimeError(f"Column {i} changed after reopening the OPJU")
                rec["verified_rows"] = len(expected[0])
                if expected_display is not None:
                    if ws.name != "Raw" or book[1].name != "Display":
                        raise RuntimeError("Could not find Raw and Display sheets")
                    for i, column in enumerate(expected_display):
                        if book[1].to_list(i) != column:
                            raise RuntimeError(f"Display column {i} changed after reopening the OPJU")
                    rec["verified_display_rows"] = len(expected_display[0])
            if not any(rec["plot_counts"]):
                raise RuntimeError("Reopened OPJU has no plotted series")
        rec["ok"] = True
    except SyntaxError as exc:
        rec["error_code"] = "python_syntax"
        rec["error_message"] = str(exc)
        rec["line"] = exc.lineno
        rec["column"] = exc.offset
        rec["traceback"] = traceback.format_exc()
    except BaseException as exc:
        rec["error_code"] = rec.get("error_code") or ("target_not_found" if isinstance(exc, LookupError) and script_path == "<figure>" else "python_exception")
        rec["error_message"] = f"{type(exc).__name__}: {exc}"
        tb = exc.__traceback__
        while tb is not None:
            if tb.tb_frame.f_code.co_filename == script_path:
                rec["line"] = tb.tb_lineno
            tb = tb.tb_next
        rec["traceback"] = traceback.format_exc()
        if "op" in locals():
            rec["windows_after"] = _count_windows(op)

def _main():
    with open(JOB_PATH, "r", encoding="utf-8") as fh:
        job = json.load(fh)
    rec = {}
    done = []
    try:
        if job.get("batch"):
            for index, item in enumerate(job["batch"]):
                rec = {}
                _render({**job, **item}, rec, index > 0)
                if not rec["ok"]:
                    rec["error_message"] = f'{item["base_name"]}: {rec["error_message"]}'
                    return
                done.append(dict(rec, base_name=item["base_name"]))
                import gc
                gc.collect()
            rec["items"] = done
        else:
            _render(job, rec, False)
    except BaseException as exc:
        rec.update(ok=False, error_code="python_exception", error_message=str(exc), traceback=traceback.format_exc())
    finally:
        _write_receipt(job["receipt_path"], rec)


_main()
