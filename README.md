# OriginPilot

用 Windows 命令行操控实际的 OriginPro。将 CSV 导入工作表，做非线性拟合、扣背景和测峰，绘制多图层、误差棒、三维曲面或等高线，也能在已有 OPJU 副本中修改指定图层。每次原生绘图得到可编辑的 OPJU、PNG、PDF 和 SVG，保存后重开工程核对。

[下载 Windows x64 版](https://github.com/s010mn/OriginPilot/releases/latest) · [组合操作手册](docs/COMPOSE.md) · [实机盲测报告](docs/TRIALS.md) · [双面板科研图实测](docs/RESEARCH.md) · [版本支持范围](docs/COMPATIBILITY.md) · [代理操作说明](skills/originpilot/SKILL.md) · [其他项目对照](docs/COMPARISON.md) · [更新记录](CHANGELOG.md)

![Origin 原生双面板标定图。上方为两组逐点误差棒与拟合线，下方为带符号残差](docs/calibration.png)

[查看只改下图标题后的版本](docs/revision.png) · [下载同一份合成 CSV](examples/calibration.csv)

## 用示例画第一张图

需要 Windows x64 和已完成授权、首次启动及 COM 注册的 OriginPro。优先支持现行版本，实测 2027（10.400137，内置 Python 3.14.6）。目标兼容 2020 起的版本。2020/2020b 使用 PyOrigin，2021 起优先使用 originpro。两条接口均在 2027 上跑过实机，旧版仍待各自实机验收。无需安装外部 Python、Rust 或 MCP 服务。

下载 ZIP，解压并进入含 `originpilot.exe` 的目录。保留等价的 `origin2027.exe` 供已有脚本调用。以下示例使用 PowerShell 7。

```powershell
$exe = (Resolve-Path .\originpilot.exe).Path
& $exe doctor
& $exe plot .\examples\demo.csv --kind line-symbol --xlabel '时间 (s)' --ylabel '响应量' --expect-layers 1
& $exe inspect .\out\figure.opju
```

在 `out` 下找到 `figure.opju`、`figure.png`、`figure.pdf`、`figure.svg`。示例绘图回执应包含 `"verified_rows":9` 和 `"plot_counts":[2]`。这代表同一图层中有两条曲线。打开 PNG 确认图例、刻度、单位和曲线。再次绘制时加 `--base-name figure2`，默认保留原文件。

## 从多份数据组合一张图

用 [compose](docs/COMPOSE.md) 指定表、计算步骤和图层。以下三个清单可分别执行，原始数据在 [examples](examples) 中。路径相对清单本身。

```powershell
& $exe compose .\examples\compose.json --dry-run
& $exe compose .\examples\compose.json --expect-layers 2 --out-dir .\results --base-name response
& $exe compose .\examples\peaks.json --expect-layers 1 --out-dir .\results --base-name bands
& $exe compose .\examples\surface.json --expect-layers 1 --out-dir .\results --base-name field
& $exe inspect .\results\field.opju --rows 2
```

`fit` 调用 Origin NLFit。峰位、半高宽和积分面积由内置 Python 计算，口径见手册。三维图以完整均匀 XYZ 网格建矩阵，散乱点也可直接画三维散点。保存后重开比对工作表与矩阵。请检查实际导出图的标签、图例、单位和遮挡。三维 SVG 可能含位图。使用 `tools/compose.ps1` 可一次执行并核对三个例子。

## 拟合、绘图、按指定图层改稿

从解压目录运行。用随附的 13 行合成数据完成上图和改稿。一般使用只需 `calibrate` 和 `revise` 两条命令。两者都使用独立后台实例，要求 `originpro` 接口。只打开可信工程。

```powershell
$exe = (Resolve-Path .\originpilot.exe).Path
$job = @('calibrate', '.\examples\calibration.csv', '--x', 'concentration',
         '--y', 'A', 'B', '--yerr', 'A_sd', 'B_sd', '--xlabel', 'Concentration (mg/L)',
         '--ylabel', 'Signal (mV)', '--residual-label', 'Residual (mV)',
         '--out-dir', '.\initial', '--base-name', 'calibration')
& $exe @job --dry-run
if ($LASTEXITCODE) { throw 'Check the CSV and column names' }
& $exe @job
if ($LASTEXITCODE) { throw 'Check the calibration receipt' }
& $exe revise .\initial\calibration.opju --layer 2 --ylabel 'Observed - fit (mV)' --out-dir .\revision --base-name revision
```

- `calibrate` 对 1 至 4 列响应分别做带截距的未加权最小二乘拟合。至少 3 行，X 和各响应均须有变化。重复测量保留原行。下图残差为实测值减去拟合值。误差棒按给出的正数画成上下对称的区间，不参与加权。
- 实机用 Origin 重算斜率、截距、R²，与离线计算核对。OPJU 中的 `Calibration` 表保存选中的原始列、拟合值、残差和零线，`OLS` 表保存系数和 RMSE。**这些是静态列**，修改数据后请重新运行标定。
- `inspect` 可查 `result.graphs`。多图页用 `--graph` 指定短名。图层和图内对象从 1 起计数，误差棒也占编号。改稿还可指定 `--xlabel`、`--xlim 0 12`、`--ylim -2 2` 或 `--plot 2 --color '#17795E'`。范围调整仅适用于线性轴。先核对回执中的 `result.verification`，再看图例、遮挡和文字。
- 普通散点图和折线加符号图也支持 `--yerr`，列顺序与 `--y` 一致。批次清单中写 `"yerr":["A_sd","B_sd"]`。误差棒缺边或对不上输入值时不会发布结果。

## 导入自己的数据

文件采用 UTF-8，可带 BOM。首行写互不重复的列名，逗号分隔。默认将第一列用作 X，其余列用作 Y。如果有文本列，显式选择数值列。按列名匹配优先，也支持从 0 开始的列号。按 CSV 原顺序绘制，空值、非有限数值和错误引号会报错。每个文件最多 64 MiB，单条记录最多 1 MiB，所选数值总数含 X 最多 200 万。

```powershell
$job = @('plot', '.\examples\demo.csv', '--x', 'time', '--y', 'reference', 'response',
         '--kind', 'scatter', '--xlabel', '时间 (s)', '--ylabel', '响应量',
         '--out-dir', '.\out', '--base-name', '散点对比', '--expect-layers', '1')
& $exe @job --dry-run
& $exe @job --reuse
```

- `--dry-run` 只检查数据和参数，返回列名、行数、图型、版式与轴标题。不会启动 Origin，也不会检查磁盘重名。
- `--kind` 支持 `line`、`line-symbol`、`scatter`、`column`。`--style` 默认 `publication`（闭合四框内刻度、非负自动轴从 0 起步、克制学术色板、严格框内透明无框图例并经 `verification.legends_inside` 核验、常规 Times New Roman 与中文宋体混排，柱图带 `0.60 pt` 细黑边）；需要 0.5.0 原有 Arial 外观时传 `--style classic`。`--width-mm` 是检查印刷字号时的目标宽度。内置绘图导出宽 2400 像素的 PNG。
- `PyOrigin` 后端在省略 `--style` 时自动回退到 `classic` 并在回执 `verification.style_fallback` 注明；显式指定 `--style publication` 时返回 `unsupported_style`。透明无框图例因缺少白底矩形边界，审计会按预期标记 `LEGEND_UNCHECKED` / `review`，请打开 PNG 复核。
- 首次和后续调用都加 `--reuse` 才能复用。在可信目录保留同名 `.originpilot.json` 和四份文件。命中时校验绘图请求、版本、检查参数和四个 SHA-256，返回原 `run_id` 和 `result.replayed=true`。这次没有重新绘图或重开 OPJU。换机、升级 Origin 或修改模板后如需新图，请换名重画。回执无签名。
- 已有文件不覆盖。生成在独立临时目录中进行，核验后逐文件移入目标目录。若发布中途遇到同名文件，`artifacts` 仅列已发布的部分。图检失败时保留已生成文件供排查。

## 多张图一次完成

```powershell
& $exe batch .\examples\batch.json --out-dir .\bundle --dry-run
& $exe batch .\examples\batch.json --out-dir .\bundle --reuse
& $exe scan .\bundle\overview.png .\bundle\detail.png
```

清单见 [batch.json](examples/batch.json)。每个任务有文件名 `name` 和 `csv`，相对路径按清单位置解析。可选 `kind`、`x`、`y` 数组、`xlabel`、`ylabel`、`style` 和 `max_y_error`，也可通过命令行的 `--style classic` 或 `--style publication` 统一覆盖整批版式。清单上限 1 MiB，共 1 至 256 项。先预检全部输入，有错查 `result.issues`。执行时先把各项输入写到本机临时目录，逐份校验并载入。一个后台实例依次生成独立工程，每次清空上一个私有工程，全部通过才将临时目录改名发布。目标目录必须尚不存在，整批默认限时 600 秒，可加 `--timeout` 调整。

两个任务应返回 8 个 `artifacts`。各图的行数、曲线数和检查意见在 `result.jobs`。目录中另有 `batch.originpilot.json`，用 `--reuse` 重复提交会验证请求和所有文件，任何一份变化都会拒绝复用。开关和版本会影响复用键，已安装 Origin 版本和模板变动需主动换目录。

## 很长的折线

默认绘制所有输入行。若希望降低曲线编辑成本，且已知容许的纵向误差，可为严格递增 X 的 `line` 指定 `--max-y-error 0.001`。它以各列的 Y 原单位为准。工具在原始采样点上核对分段直线的纵向偏差，保留首尾和每列极值。不适用于阶梯、平滑线、对数变换后的视觉误差或需要逐点标记的图。

工程保存完整 `Raw` 表和用于作图的 `Display` 表。后者是静态副本，修改原表后需重新生成。核对 `verified_rows`、`verified_display_rows` 及 `plot.display.measured_y_errors`。一组带窄峰的 400,001 行样本在 0.001 容差下保留 128 个显示点，最大偏差约 0.000998。实际点数取决于数据，详见[复核方法](docs/COMPARISON.md)。

## 离线批量检查 PNG

`scan` 按输入顺序返回每张图的 SHA-256、分辨率、墨迹和留白。空图或损坏文件使进程返回 10，其余图仍有结果。触边或墨迹极少会标记 `review`。适合静态、白底展示的 PNG，每张限 64 MiB、3200 万像素。最多同时处理 4 张。仅图形检查无需安装 Origin。

常驻使用 `& $exe scan --jsonl`。每行送一个 UTF-8 JSON 数组，例如 `["a.png","b.png"]`。每行最多 1 MiB、4096 个路径，逐行接收一条回执并检查其中的 `exit_code`。坏请求返回 2，进程继续读下一行，正常读到 EOF 后退出 0。

## 让代理使用

把解压目录加入当前会话的 `PATH`，将整个 `skills\originpilot` 复制到 Codex 的技能目录，然后新开会话。已有同名技能时先比较内容。

```powershell
$env:Path = "$(Get-Location);$env:Path"
$skills = Join-Path $HOME '.codex\skills'
New-Item -ItemType Directory -Force -Path $skills | Out-Null
if (!(Test-Path "$skills\originpilot")) { Copy-Item .\skills\originpilot $skills -Recurse }
```

可以直接说「用 $originpilot 画出这份 CSV 的两条响应曲线，保留旧文件，给我可编辑工程和图片，检查末点是否被图例遮挡。」跨会话使用时可将 exe 放在已加入 PATH 的目录，或提供完整路径。

## 如何判断成功

除帮助、版本、`doc --plain` 和流式检查外，标准输出为一行 UTF-8 JSON。要求进程退出码为 0 且 `ok=true`。`schema_version` 当前为 1。绘图看 `result.out_dir`、`artifacts`、`result.plot_counts` 和 `result.verified_rows`。后者表示重开并逐列比对通过的记录数。`inspect` 只检查工程结构。自定义脚本通常没有原表可对照。

| 回执 | 接下来做什么 |
|---|---|
| `audit.status=review` | 查 `audit.report.counts` 和 `issues`。`LEGEND_UNCHECKED` 表示未能定位图例，放大 PNG 查看。 |
| `invalid_number` | `detail.line` 从表头第 1 条记录算起，`column` 从 1 开始。确认源数据，保留缺失值的含义。 |
| `output_exists`、`reuse_mismatch` | 换新目录或新文件名。 |
| `lock_timeout` | 等当前任务结束或增加 `--lock-timeout`。同一 Windows 登录会话内串行执行。 |
| `timeout` | 停止重试。工作进程已终止，独立 Origin 可能仍在运行。核查进程，避免批量结束 Origin。 |
| `audit_failed`、`audit_incomplete` | 检查图层数、画布、导出文件和缺失的证据，修正后换名重试。 |
| `python_exception` | 查看 `detail`、`hint` 和 `origin_python_traceback`。 |

## 进阶操作

```powershell
& $exe audit --png .\out\figure.png --svg .\out\figure.svg --pdf .\out\figure.pdf --expect-layers 1
& $exe run-py --script-file .\examples\curve.py --out-dir .\out --base-name custom --audit
& $exe doc --topic layers --plain
& $exe --help
```

`audit` 离线运行。`--expect-layers` 自动开启图检。检查结果受 SVG 结构和字体影响，无法保证没有遮挡。`run-py` 只执行可信代码，导出时调用 `export_graph(gp)`，宿主同时注入同源的 `pub` 样式助手（`pub.colors`、`pub.bar_fills`、`pub.text(s)`、`pub.axes(layer)`、`pub.legend(layer)`、`pub.column(layer, curve, index, total)`）。`ORIGIN2027_OUT_DIR` 是临时目录，`ORIGIN2027_DEST_DIR` 指向最终目录。仅发布与 `ORIGIN2027_BASE_NAME` 同名的四种文件。脚本预检不能隔离恶意代码。只打开可信工程。工具对生成的工程执行 12 个窗口上限检查。

`status`、`lt` 和 `dismiss` 是单独的桌面诊断命令。日常绘图无需调用。`dismiss` 仅请求关闭已识别的图层过小提示。用户数据、工程、SVG 和回执可能含敏感信息，应留在本机。

## 开发与复核

Windows x64、MSVC 工具链和 Rust 1.95。源码构建后用 `.\target\release\origin2027.exe`。CI 运行离线测试。后三项实机测试要求有授权的本地 Origin。

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
python tests/compatibility.py
python tests/intervals.py
python tests/peaks.py
python tests/samples.py
cargo build --release --locked
.\tools\package.ps1
.\tools\smoke.ps1 -AllKinds
.\tools\benchmark.ps1 -Trials 5
.\tools\science.ps1 -Exe .\target\release\origin2027.exe
.\tools\compose.ps1 -Exe .\target\release\origin2027.exe
```

解压版运行实机脚本时加 `-Exe .\origin2027.exe`。OriginPilot 是独立工具，未捆绑 OriginPro 或其许可证。
