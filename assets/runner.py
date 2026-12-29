# -*- coding: utf-8 -*-
import ast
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
                if node.func.attr == "lt_exec" and node.args and isinstance(node.args[0], ast.Constant) and isinstance(node.args[0].value, str):
                    low = node.args[0].value.lower()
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


def _main():
    with open(JOB_PATH, "r", encoding="utf-8") as fh:
        job = json.load(fh)

    run_id = job["run_id"]
    script_path = job["script_file"]
    out_dir = job["out_dir"]
    base_name = job["base_name"]
    receipt_path = job["receipt_path"]

    rec = {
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
    }

    src = job["source"]
    rec["pid"] = os.getpid()
    if rec["pid"] in job["desktop_pids"]:
        rec.update(error_code="desktop_refused", error_message="Refusing to run in a pre-existing Origin process")
        _write_receipt(receipt_path, rec)
        return

    rec["private_instance"] = True
    bad = _check_ast(src, script_path)
    if bad is not None:
        rec["error_code"], rec["error_message"], rec["line"], rec["column"] = bad
        _write_receipt(receipt_path, rec)
        return


    expected = None

    def export_graph(gp, width=2400, *, columns=None):
        """保存可编辑工程和同名 PNG、PDF、SVG。"""
        nonlocal expected
        expected = columns
        gp.activate()
        stem = Path(out_dir) / base_name
        if not op.save(str(stem) + ".opju"):
            raise RuntimeError("op.save failed")
        for ext in ("png", "pdf", "svg"):
            path = str(stem) + "." + ext
            gp.save_fig(path, width=width if ext == "png" else 0)
            if not Path(path).is_file():
                raise RuntimeError(f"Origin did not export {ext}")

    def describe_project():
        """从重开的工程读取结构，不把单元格值写入回执。"""
        rec["sheets"] = [
            dict(book=book.name, sheet=ws.name, rows=ws.rows, columns=ws.cols)
            for book in op.pages("w") for ws in book
        ]
        rec["plot_counts"] = [len(layer.plot_list()) for g in op.pages("g") for layer in g]

    try:
        import originpro as op
        rec["origin_version"] = op.lt_float("@V")
        if not 10.4 <= rec["origin_version"] < 10.5:
            raise RuntimeError("OriginPro 2027 is required. Check the registered Origin COM version.")
        rec["windows_before"] = _count_windows(op)
        if job["probe"]:
            if job["project"]:
                if not op.open(job["project"], readonly=True):
                    raise RuntimeError("Origin could not open this project")
                describe_project()
            import sys
            rec["python"] = sys.version.split()[0]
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
            "export_graph": export_graph,
            "ORIGIN2027_OUT_DIR": out_dir,
            "ORIGIN2027_DEST_DIR": job["destination"],
            "ORIGIN2027_BASE_NAME": base_name,
        }
        compiled = compile(src, script_path, "exec")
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
            if not op.open(str(project), readonly=True):
                raise RuntimeError("Origin could not reopen the exported OPJU")
            rec["reopened"] = _count_windows(op)
            describe_project()
            if expected is not None:
                ws = next(op.pages("w"))[0]
                if rec["plot_counts"] != [len(expected) - 1]:
                    raise RuntimeError("Curve count changed after reopening the OPJU")
                for i, column in enumerate(expected):
                    if ws.to_list(i) != column:
                        raise RuntimeError(f"Column {i} changed after reopening the OPJU")
                rec["verified_rows"] = len(expected[0])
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
        rec["error_code"] = "python_exception"
        rec["error_message"] = f"{type(exc).__name__}: {exc}"
        tb = exc.__traceback__
        while tb is not None:
            if tb.tb_frame.f_code.co_filename == script_path:
                rec["line"] = tb.tb_lineno
            tb = tb.tb_next
        rec["traceback"] = traceback.format_exc()
        if "op" in locals():
            rec["windows_after"] = _count_windows(op)
    finally:
        _write_receipt(receipt_path, rec)


_main()
