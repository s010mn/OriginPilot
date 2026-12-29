"""在一组固定 PNG 上比较SHA-256、像素宽高和空图判断。"""
import argparse
import hashlib
import json
import os
import platform
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
PIN = "effedffb9f7f4ed73ae7c2e35244e5fc6bef4292"


def fingerprint(path):
    """为每个样例提供独立的参照，完整哈希计算不计入任何一方的时间。"""
    payload = path.read_bytes()
    return hashlib.sha256(payload).hexdigest(), len(payload)


def main():
    """先预热并验证双方，再交替测量两个实际入口。"""
    parser = argparse.ArgumentParser()
    parser.add_argument("source", type=Path, help="Trusted local Ge-Shun/origin-mcp checkout")
    parser.add_argument("--exe", type=Path, default=HERE.parent / "target/release/origin2027.exe")
    parser.add_argument("--rounds", type=int, default=5)
    args = parser.parse_args()
    if args.rounds < 5:
        parser.error("at least five pairs required")
    src = args.source.resolve()
    sha = subprocess.check_output(["git", "-C", str(src), "rev-parse", "HEAD"], text=True).strip()
    if sha != PIN or subprocess.check_output(["git", "-C", str(src), "status", "--porcelain", "--", "src"]):
        parser.error(f"use an unmodified checkout at {PIN}")
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(src / "src"))
    from origin_mcp.client import OriginClient
    import origin_mcp

    if not Path(origin_mcp.__file__).resolve().is_relative_to(src):
        raise RuntimeError("wrong origin_mcp on Python path")
    client = OriginClient()
    docs = HERE.parent / "docs"
    paths = [docs / "demo.png", docs / "comparison.png", *sorted((HERE / "png").glob("*.png"))]
    refs = [(fingerprint(p)[0], 2400, 1701, p.name in {"09-white.png", "10-transparent.png"}) for p in paths]
    if len(paths) != 10 or len({r[0] for r in refs}) != 10:
        raise RuntimeError("expected ten distinct files")

    def ge():
        """预先导入 Python，一次构建客户端，直接调用本地文件检查接口。"""
        reports = [client.inspect_export(p) for p in paths]
        return [(r["sha256"], r["width"], r["height"], not r["image_quality"]["has_visual_content"]) for r in reports]

    def pilot(warm=False):
        """分别测量含进程启动和常驻模式，两者均解析完整回执。"""
        if warm:
            worker.stdin.write((json.dumps([str(p) for p in paths]) + "\n").encode())
            worker.stdin.flush()
            answer = json.loads(worker.stdout.readline())
        else:
            run = subprocess.run([args.exe, "scan", *paths], capture_output=True, timeout=120)
            answer = json.loads(run.stdout)
            if run.returncode != 10:
                raise RuntimeError(f"unexpected status {run.returncode}")
        if answer["exit_code"] != 10 or answer["error"] != "scan_failed" or answer["result"]["counts"]["error"] != 0:
            raise RuntimeError(f"unexpected reply: {answer}")
        return [(r["sha256"], r["width"], r["height"], r["status"] == "blank") for r in answer["result"]["files"]]

    worker = subprocess.Popen([args.exe, "scan", "--jsonl"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    stats = {"origin_mcp": [], "originpilot": [], "originpilot_jsonl": []}
    sides = [("origin_mcp", ge), ("originpilot", pilot), ("originpilot_jsonl", lambda: pilot(True))]
    for index in range(args.rounds + 1):
        for key, run in (sides if index % 2 else reversed(sides)):
            started = time.perf_counter_ns()
            actual = run()
            ms = (time.perf_counter_ns() - started) / 1_000_000
            if actual != refs:
                raise RuntimeError(f"{key} result mismatch for {[p.name for i,p in enumerate(paths) if i>=len(actual) or actual[i]!=refs[i]]}")
            if index:
                stats[key].append(round(ms, 3))
                print(f"{index} {key} {ms:.3f} ms", file=sys.stderr, flush=True)
    worker.stdin.close()
    if worker.wait(timeout=10):
        raise RuntimeError("scan worker failed")
    medians = {k: statistics.median(v) for k, v in stats.items()}
    print(json.dumps({
        "origin_mcp_commit": sha, "originpilot_exe_sha256": fingerprint(args.exe)[0],
        "python": platform.python_version(), "logical_cpus": os.cpu_count(),
        "files_per_round": len(paths), "expected_blank": 2, "errors": 0,
        "rounds": args.rounds, "ms": stats, "medians_ms": medians,
        "ratio": round(medians["origin_mcp"] / medians["originpilot"], 2),
        "ratio_jsonl": round(medians["origin_mcp"] / medians["originpilot_jsonl"], 2),
    }, indent=2))


if __name__ == "__main__":
    main()
