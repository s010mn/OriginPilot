# OriginPilot

在 Windows 上把 CSV 画成可编辑的 OriginPro 2027 工程，同时交付 PNG、PDF 和 SVG。每次绘图都用独立的后台 Origin 实例。保存后，`plot` 会重新打开 OPJU，逐列比较数值并核对曲线数。

[下载 Windows x64 版](https://github.com/s010mn/OriginPilot/releases/latest) · [给代理的操作说明](skills/originpilot/SKILL.md) · [同数据实测与竞品比较](docs/COMPARISON.md) · [更新记录](CHANGELOG.md)

![用随附 demo.csv 生成的两条曲线，右上方留出图例空间](docs/demo.png)

## 用示例画第一张图

需要 Windows x64 和已完成授权、首次启动及 COM 注册的 OriginPro 2027。程序使用 Origin 内置 Python 和 `originpro`，无需安装外部 Python、Rust 或 MCP 服务。实测 Origin 10.400137，内置 Python 3.14.6。当前接受的 COM 版本范围为 `10.4 ≤ @V < 10.5`。

下载 ZIP，解压并进入含 `origin2027.exe` 的目录。以下示例使用 PowerShell 7。

```powershell
$exe = (Resolve-Path .\origin2027.exe).Path
& $exe doctor
& $exe plot .\examples\demo.csv --kind line-symbol --xlabel '时间 (s)' --ylabel '响应量' --expect-layers 1
& $exe inspect .\out\figure.opju
```

在 `out` 下找到 `figure.opju`、`figure.png`、`figure.pdf`、`figure.svg`。示例绘图回执应包含 `"verified_rows":9` 和 `"plot_counts":[2]`。这代表同一图层中有两条曲线。打开 PNG 确认图例、刻度、单位和曲线。再次绘制时加 `--base-name figure2`，默认保留原文件。

## 导入自己的数据

文件采用 UTF-8，可带 BOM。首行写互不重复的列名，逗号分隔。默认将第一列用作 X，其余列用作 Y。如果有文本列，显式选择数值列。按列名匹配优先，也支持从 0 开始的列号。按 CSV 原顺序绘制，空值和非有限数值会报错。

```powershell
$job = @('plot', '.\examples\demo.csv', '--x', 'time', '--y', 'reference', 'response',
         '--kind', 'scatter', '--xlabel', '时间 (s)', '--ylabel', '响应量',
         '--out-dir', '.\out', '--base-name', '散点对比', '--expect-layers', '1')
& $exe @job --dry-run
& $exe @job --reuse
```

- `--dry-run` 只检查数据和参数，返回列名、行数、图型与轴标题。不会启动 Origin，也不会检查磁盘重名。
- `--kind` 支持 `line`、`line-symbol`、`scatter`、`column`。`--width-mm` 是检查印刷字号时的目标宽度。内置绘图导出宽 2400 像素的 PNG。
- 首次和后续调用都加 `--reuse` 才能复用。在可信目录保留同名 `.originpilot.json` 和四份文件。命中时校验绘图请求、版本、检查参数和四个 SHA-256，返回原 `run_id` 和 `result.replayed=true`。这次没有重新绘图或重开 OPJU。换机、升级 Origin 或修改模板后如需新图，请换名重画。回执无签名。
- 已有文件不覆盖。生成在独立临时目录中进行，核验后逐文件移入目标目录。若发布中途遇到同名文件，`artifacts` 仅列已发布的部分。图检失败时保留已生成文件供排查。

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

除帮助、版本、`doc --plain` 外，标准输出为一行 UTF-8 JSON。要求进程退出码为 0 且 `ok=true`。`schema_version` 当前为 1。绘图看 `result.out_dir`、`artifacts`、`result.plot_counts` 和 `result.verified_rows`。后者表示重开并逐列比对通过的记录数。`inspect` 只检查工程结构。自定义脚本通常没有原表可对照。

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

`audit` 离线运行。`--expect-layers` 自动开启图检。检查结果受 SVG 结构和字体影响，无法保证没有遮挡。`run-py` 只执行可信代码，导出时调用 `export_graph(gp)`。`ORIGIN2027_OUT_DIR` 是临时目录，`ORIGIN2027_DEST_DIR` 指向最终目录。仅发布与 `ORIGIN2027_BASE_NAME` 同名的四种文件。脚本预检不能隔离恶意代码。只打开可信工程。工具对生成的工程执行 12 个窗口上限检查。

`status`、`lt` 和 `dismiss` 是单独的桌面诊断命令。日常绘图无需调用。`dismiss` 仅请求关闭已识别的图层过小提示。用户数据、工程、SVG 和回执可能含敏感信息，应留在本机。

## 开发与复核

Windows x64、MSVC 工具链和 Rust 1.95。源码构建后用 `.\target\release\origin2027.exe`。CI 运行离线测试。后两项实机测试要求有授权的本地 Origin。

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
.\tools\package.ps1
.\tools\smoke.ps1 -AllKinds
.\tools\benchmark.ps1 -Trials 5
```

解压版运行实机脚本时加 `-Exe .\origin2027.exe`。OriginPilot 是独立工具，未捆绑 OriginPro 或其许可证。
