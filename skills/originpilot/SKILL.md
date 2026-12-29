---
name: originpilot
description: 在 Windows 上用 OriginPilot 和实机 OriginPro 2027 把 CSV 绘成可编辑的 OPJU，导出 PNG、PDF、SVG，运行可信 originpro 脚本，或检查已有 Origin 工程及图片。用户提到 Origin 绘图、origin2027.exe、OPJU 或 Origin 导出时使用。
---

# OriginPilot

优先用 `plot`。只在自定义图层、标注或布局时用 `run-py`。两者都新建独立后台实例。无需先打开桌面 Origin，也无需点击界面。不要调用其他桌面驱动、清空现有工程或结束用户的 Origin 进程。

## 先找到命令

在解压目录使用 `$exe = (Resolve-Path .\origin2027.exe).Path`。已安装时用 `$exe = (Get-Command origin2027.exe).Source`。源码构建产物在 `target\release\origin2027.exe`。用 `& $exe --version` 检查版本，要求 0.2.0 或更新。环境未知或上次连接失败时运行 `& $exe doctor`。仅做离线检查可跳过。

## 画 CSV

输入为 UTF-8 逗号分隔文件，第一行是唯一列名。先读表头。按用户指定的含义选列，优先用列名。也可用从 0 开始的序号，数字列名优先。默认首列 X，其他列全部 Y。只选数值列，保留行序和原文件。不要擅自填空、删行或改单位。

以下 PowerShell 7 命令在同一会话中执行。替换文件名、列名、图型和轴标题。使用全新的输出名。
```powershell
$plotArgs = @('plot', '.\examples\demo.csv', '--x', 'time', '--y', 'reference', 'response', '--kind', 'line-symbol', '--xlabel', 'Time (s)', '--ylabel', 'Response', '--out-dir', '.\out', '--base-name', 'demo')
$check = & $exe @plotArgs --dry-run | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$check.ok) { $check | ConvertTo-Json -Depth 8; return }
$r = & $exe @plotArgs --expect-layers 1 | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$r.ok) { $r | ConvertTo-Json -Depth 9; return }
$r | ConvertTo-Json -Depth 9
```

`--kind` 取 `line`、`line-symbol`、`scatter` 或 `column`。图层数与曲线数不同。两条曲线共用坐标轴时是 1 个图层，`result.plot_counts` 应为 `[2]`。预检不会创建文件，也不会检查是否重名。

## 判断是否交付

- 只接受退出码 0 且 `ok=true`。预检的 `dry_run=true` 不能充当绘图结果。核对 `result.verified_rows`、`result.plot_counts` 和四个 `artifacts`。文件路径由 `result.out_dir` 和各项的 `file` 拼接。
- 用 `& $exe inspect '.\out\demo.opju'` 独立重开可信工程。核对 `result.sheets` 的行列数及各层曲线数。不要用外部 COM 的 Load 推断工作表为空。
- 查看 PNG 的曲线、图例、刻度、单位和遮挡。`audit.status=review` 时查看 `audit.report.counts` 和 `issues`，说明待核项。遇到 `LEGEND_UNCHECKED` 时重点看图例与末点是否重叠。离线复核用 `& $exe audit --png .\out\demo.png --pdf .\out\demo.pdf --svg .\out\demo.svg --expect-layers 1`。
- 仅在本机处理用户数据。SVG 可能含数据点，OPJU 包含原始列。交付本地文件链接和核对结果，不上传用户材料。

## 重复任务

只有用户希望复用旧结果时才在首次和后续的同一条绘图命令加 `--reuse`。保留同名 `.originpilot.json`。命中时 `result.replayed=true`，这次仅核验请求和四个文件的 SHA-256，没有重新启动 Origin。遇到 `reuse_mismatch` 换名并重新绘制。只复用可信目录中的回执。

## 出错时

看 `error`、`detail`、`hint` 和 `origin_python_traceback`。列错误按表头修正，数值错误按 `detail.line` 和 `column` 定位，表头记为第 1 条记录，带引号的多行字段按一条记录计。遇到 `output_exists` 换一个新名称，保留已有结果。`lock_timeout` 可等待后增加 `--lock-timeout` 重试一次。`timeout` 可能有作业仍在运行，先检查输出和进程，不自动重复提交。原样失败两次时停止重试，报告证据。不要用 `--allow-partial` 掩盖缺文件。

## 自定义绘图

只运行可信脚本。使用 Origin 内置 Python 的 `import originpro as op` 建工作表和图页，最后调用宿主提供的 `export_graph(gp)`。无需另写四个导出命令。运行 `& $exe run-py --script-file .\examples\curve.py --out-dir .\out --base-name custom --expect-layers 1`。查用法可执行 `& $exe doc --topic layers --plain`，另有 plots、symbols、text、objects、export、project。脚本中用 `ORIGIN2027_DEST_DIR` 查找已有文件，`ORIGIN2027_OUT_DIR` 是本次专用临时目录。只发布四种同名文件。自定义脚本的 `verified_rows` 通常为空，须另核源数据。脚本检查不能隔离恶意代码。
