---
name: originpilot
description: 在 Windows 上用 OriginPilot 和实机 OriginPro（目标 2020 及以上）把单份或多份 CSV 绘成可编辑的 OPJU，导出 PNG、PDF、SVG，绘制标定与残差双面板、核对误差棒、修改已有 OPJU 的轴或颜色、运行可信 originpro 脚本，或检查已有 Origin 工程及图片。用户提到 Origin 绘图、origin2027.exe、OPJU 或 Origin 导出时使用。
---

# OriginPilot

双面板线性标定用 `calibrate`，修改现有图用 `revise`，一张普通图用 `plot`，多张独立图用 `batch`，只查 PNG 用离线 `scan`。只在自定义图层、标注或布局时用 `run-py`。绘图会新建独立后台实例。无需先打开桌面 Origin，也无需点击界面。不要调用其他桌面驱动、清空现有工程或结束用户的 Origin 进程。

## 先找到命令

在解压目录使用 `$exe = (Resolve-Path .\origin2027.exe).Path`。已安装时用 `$exe = (Get-Command origin2027.exe).Source`。源码构建产物在 `target\release\origin2027.exe`。用 `& $exe --version` 检查版本，要求 0.4.0 或更新。环境未知或上次连接失败时运行 `& $exe doctor`。仅做离线检查可跳过。检查 `result.origin_version` 和 `result.engine`。2027 是实机验证版本。2020/2020b 自动选 `pyorigin`，自 2021 优先选 `originpro`。旧版报告 `unverified` 时先用随附样例在新目录验收，报告实际版本和通过范围。不要改 COM 注册，不要把命令名称当成 Origin 版本。

## 画标定曲线、误差棒和残差

用 `calibrate` 做自由截距的未加权线性最小二乘拟合。适用于有变化的 1 至 4 个响应列和至少 3 行观测。保留重复测量。只有用户提供逐点对称误差时才加 `--yerr`，按 `--y` 同一顺序一一匹配，全部须为正。误差量只用于画图。需要加权、固定截距或非线性模型时不要套用。此命令和 `revise` 要求 originpro 后端，已实测 OriginPro 2027。

```powershell
$argsFit = @('calibrate', '.\examples\calibration.csv', '--x', 'concentration',
             '--y', 'A', 'B', '--yerr', 'A_sd', 'B_sd', '--xlabel', 'Concentration (mg/L)',
             '--ylabel', 'Signal (mV)', '--residual-label', 'Residual (mV)',
             '--out-dir', '.\initial', '--base-name', 'calibration')
$plan = & $exe @argsFit --dry-run | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$plan.ok) { $plan | ConvertTo-Json -Depth 8; return }
$fit = & $exe @argsFit | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$fit.ok) { $fit | ConvertTo-Json -Depth 10; return }
$fit.result.verification | ConvertTo-Json -Depth 8
```

对照 `result.calibration.fits` 与 `result.verification.native_ols` 的斜率、截距和 R²。残差按实测值减拟合值计算。示例重开后应有 2 层、`plot_counts=[6,3]`，`verification.verified_rows=13`，`verification.error_bars.caps=52`。查看图例、遮挡、量纲和误差棒，`subpixel_intervals` 大于零时提醒用户有误差棒小到难以分辨。工程中的拟合和残差列是静态值，改数据后要重跑。只画误差棒可用 `plot --kind scatter` 或 `line-symbol` 加相同的 `--y` 和 `--yerr`，批处理用 `yerr` 数组。

## 在已有工程上改稿

先确认工程可信。用 `inspect` 查 `result.graphs`，多图页指定 `--graph` 短名。图层和图层内的绘图对象从 1 开始计数，误差棒也占编号。用独立输出名，保留原件。

```powershell
$file = '.\initial\calibration.opju'
$before = (Get-FileHash $file).Hash
& $exe inspect $file
$edit = & $exe revise $file --layer 2 --ylabel 'Observed - fit (mV)' --out-dir .\revision --base-name revision | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$edit.ok) { $edit | ConvertTo-Json -Depth 9; return }
if ($before -ne (Get-FileHash $file).Hash) { throw 'Source changed' }
$edit.result.verification
```

可指定 `--xlabel`、`--ylabel`、线性轴范围 `--xlim 0 10` 或 `--ylim -2 2`，或用 `--plot 1 --color '#1765A4'` 改单个对象的颜色。读回变更前后值，检查未指定的图层和图例。联动坐标轴或成组曲线引发额外改动时应停止核实，不能说已成功。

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

## 一次交付多张图

照 `examples/batch.json` 写 UTF-8 清单。`jobs` 每项必填不同的 `name` 和 `csv`，相对路径从清单所在文件夹算。多列 `y` 用数组，例如 `["reference","response"]`。可选 `kind`、`x`、`xlabel`、`ylabel`。同一坐标轴上的多条线属于一个任务。先选一个尚不存在的目录。

```powershell
$job = @('batch', '.\examples\batch.json', '--out-dir', '.\bundle')
$plan = & $exe @job --dry-run | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$plan.ok) { $plan | ConvertTo-Json -Depth 10; return }
$r = & $exe @job | ConvertFrom-Json
$r | ConvertTo-Json -Depth 12
```

检查 `result.jobs` 中每项的 `verified_rows`、`plot_counts` 和 `audit`，核对总文件数为图数的四倍。清单报错时先看 `result.issues`，索引从 0 开始。`unknown_column` 的缺失列名在对应项的 `detail.message`，从该 CSV 的表头核实名称，不按文本位置猜列。整批失败不发布目标目录。

默认全点绘图。仅在用户允许简化并明确纵向绝对容差时，对严格递增 X 的连续折线添加 `--max-y-error` 或清单的 `max_y_error`。重开工程核对 `Raw` 原表和 `Display` 显示表，要求 `verified_display_rows` 与 `plot.display.rows` 一致。做统计用原表。

## 判断是否交付

- 只接受退出码 0 且 `ok=true`。预检的 `dry_run=true` 不能充当绘图结果。普通图核对 `result.verified_rows`，标定与改稿查看 `result.verification`。核对 `result.plot_counts` 和四个 `artifacts`。文件路径由 `result.out_dir` 和各项的 `file` 拼接。
- 用 `& $exe inspect '.\out\demo.opju'` 独立重开可信工程。核对 `result.sheets` 的行列数及各层曲线数。不要用外部 COM 的 Load 推断工作表为空。
- 查看 PNG 的曲线、图例、刻度、单位和遮挡。`audit.status=review` 时查看 `audit.report.counts` 和 `issues`，说明待核项。遇到 `LEGEND_UNCHECKED` 时重点看图例与末点是否重叠。离线复核用 `& $exe audit --png .\out\demo.png --pdf .\out\demo.pdf --svg .\out\demo.svg --expect-layers 1`。
- 仅在本机处理用户数据。SVG 可能含数据点，OPJU 包含原始列。交付本地文件链接和核对结果，不上传用户材料。

- 多个 PNG 可执行 `& $exe scan '.\a.png' '.\b.png'`。即使退出码为 10 也要读完 `result.files`，逐张说明 `blank` 空图、`error` 无法读取、`review` 需人工检查。检查通过仍要看图。

## 重复任务

只有用户希望复用旧结果时才在首次和后续的同一条绘图命令加 `--reuse`。保留同名 `.originpilot.json`。命中时 `result.replayed=true`，这次仅核验请求和四个文件的 SHA-256，没有重新启动 Origin。遇到 `reuse_mismatch` 换名并重新绘制。只复用可信目录中的回执。

## 出错时

看 `error`、`detail`、`hint` 和 `origin_python_traceback`。列错误按表头修正，数值错误按 `detail.line` 和 `column` 定位，表头记为第 1 条记录，带引号的多行字段按一条记录计。遇到 `output_exists` 换一个新名称，保留已有结果。`lock_timeout` 可等待后增加 `--lock-timeout` 重试一次。`timeout` 可能有作业仍在运行，先检查输出和进程，不自动重复提交。原样失败两次时停止重试，报告证据。不要用 `--allow-partial` 掩盖缺文件。

## 自定义绘图

随附脚本要求 `originpro` 后端。不要在旧版中假定该包存在。只运行可信脚本。使用 Origin 内置 Python 的 `import originpro as op` 建工作表和图页，最后调用宿主提供的 `export_graph(gp)`。无需另写四个导出命令。运行 `& $exe run-py --script-file .\examples\curve.py --out-dir .\out --base-name custom --expect-layers 1`。查用法可执行 `& $exe doc --topic layers --plain`，另有 plots、symbols、text、objects、export、project。脚本中用 `ORIGIN2027_DEST_DIR` 查找已有文件，`ORIGIN2027_OUT_DIR` 是本次专用临时目录。只发布四种同名文件。自定义脚本的 `verified_rows` 通常为空，须另核源数据。脚本检查不能隔离恶意代码。
