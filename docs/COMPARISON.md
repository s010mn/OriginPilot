# 同一份 CSV，在 OriginPro 2027 上能交付什么

[非线性拟合、峰测量、三维与多图层盲测](TRIALS.md) 给出 0.5.0 候选版本与 OriginClient 的实机结果。该实验按任务分别检查数值、可编辑工程和导出图。

[双面板标定、逐点误差棒、残差和 OPJU 改稿](RESEARCH.md)记录了 0.4.0 的端到端实验、对照的三次尝试与重跑方法。本页保留早期单图、批次及离线性能记录。

目标任务是把两列数值绘成共用一套坐标轴的折线加点图，交付可编辑工程，并让没有桌面控制权的代理能判断结果。先看[合成输入](../examples/demo.csv)和原始 PNG。两张图均由本机 OriginPro 10.400137 直接导出，分辨率为 2400 × 1701。

| OriginPilot 0.2.0 | [Ge-Shun/origin-mcp 的 OriginClient](https://github.com/Ge-Shun/origin-mcp/tree/effedffb9f7f4ed73ae7c2e35244e5fc6bef4292) |
|---|---|
| ![OriginPilot 示例图](demo.png) | ![OriginClient 示例图](comparison.png) |
| [放大查看](demo.png) | [放大查看](comparison.png) |

两边都导出了 OPJU、PNG、PDF、SVG。在各自独立的新 Origin 实例中用 `inspect` 只读重开两个 OPJU，都读到 9 行、3 列、1 个图层、2 条曲线。OriginPilot 在绘图时还将重开的三列与输入逐项比对。对照工程只查了结构。

在本例中，右图的红线末段穿过图例中的 Response 字样。左图按序列数给图例预留了纵向空间。右图使用 `nature`，左图采用内置样式，两边均未手调。换模板、数据或布局后结果可能不同。对两个文件运行同一套离线检查，均返回 `review`。右图有 `LINE_OVER_LEGEND` 和 `LEGEND_AXIS` 估计，左图为 `LEGEND_UNCHECKED`。自动检查无法可靠判定所有图例遮挡，需要看 PNG。

## 0.3.0 离线检查十张 PNG

任务是从磁盘读入八张 Origin 实际导出图、一张纯白图、一张全透明图。每张 2400 × 1701，文件互不相同。每轮都核对十个 SHA-256、尺寸和空白判断。每个入口均预热一轮，然后交替正反顺序各测五轮，共同字段全数符合预期。

| 同一批十张图 | 五轮中位数 | 最快至最慢 | 对照耗时除以本项耗时 |
|---|---:|---:|---:|
| [Ge-Shun 的 inspect_export](https://github.com/Ge-Shun/origin-mcp/blob/effedffb9f7f4ed73ae7c2e35244e5fc6bef4292/src/origin_mcp/client/export.py)，已导入的客户端逐张调用 | 25,221.676 ms | 22,530–52,100 ms | 1× |
| OriginPilot `scan`，每批启动一个新进程 | 123.532 ms | 90.568–164.957 ms | 204.17× |
| OriginPilot `scan --jsonl`，常驻进程 | 49.900 ms | 45.745–62.296 ms | 505.44× |

这是两个现有接口完成该任务的耗时。OriginPilot 用最多 4 个线程，含管道、JSON 解析和结果提取。Ge-Shun 还计算颜色统计，算法和附加工作不同。两侧都没有启动 Origin 或通过 MCP 传输。本结果无法外推到绘图、拟合、整体产品或未公开的软件。

Windows x64，Core Ultra 5 228V，8 个逻辑处理器，Python 3.13.12。测试机器有其他负载，未独占 CPU。看[候选发布版的逐轮原始计时](../benchmarks/release.json)和[开发中较早的一轮](../benchmarks/initial.json)。早期批量 CLI 仅测得 94.25×，当时还有编译任务，差异不能归功于代码改动。两轮均保留了程序指纹。对照提交和 [v0.1.6](https://github.com/Ge-Shun/origin-mcp/releases/tag/v0.1.6) 的导出、图像质量模块内容相同。公开的[开发分支](https://github.com/Ge-Shun/origin-mcp/tree/54539c4676f23f3a8f5000a4d134aee6c84fa8a8)缺少主线已用的部分 NumPy 优化，未用它做计时对照。

复现时在独立 Python 环境安装对照仓库的依赖，将其干净检出到指定版本。在 OriginPilot 源码根目录执行以下命令。复测结果受机器与系统负载影响。

```powershell
cargo build --release --locked
git clone https://github.com/Ge-Shun/origin-mcp ..\origin-mcp
git -C ..\origin-mcp checkout --detach effedffb9f7f4ed73ae7c2e35244e5fc6bef4292
python benchmarks/compare_png.py ..\origin-mcp
```

## 0.3.0 的长折线

合成信号有 400,001 行，叠加了一个 8 毫秒宽的窄峰。用同一数组比较三种策略。原型在所有采样位置按 X 线性插值，计算 Y 绝对偏差。

| 方法 | 显示点 | 最大绝对偏差 | 最高点 X |
|---|---:|---:|---:|
| 全点 | 400,001 | 0 | 153,713 |
| 均匀取相同行数 | 128 | 2.300106 | 0 |
| 纵向容差 0.001 | 128 | 0.000998 | 153,713 |

OriginPilot 在 2027 实机批次中保存并重开了 400,001 行原表、128 行显示表和 1 条曲线，逐列相等，报告最大偏差 0.000997835577314421。完整数据仍在 OPJU，显示点减少约 3,125 倍。这个比例不能推算文件体积、绘图时间或任何其他产品的性能。Ge-Shun 的同信号导出图也保留了窄峰。

在源码仓库安装 NumPy 后运行下面的独立参考计算。原型的浮点插值与 Rust 的区间检查有舍入差异。以 CSV 原单位指定容差，统计分析用 Raw。

```powershell
python benchmarks/wave.py --csv wave.csv
.\target\release\origin2027.exe plot wave.csv --kind line --max-y-error 0.001 --out-dir wave-result --timeout 480
```

## 双曲线图复现条件

- Windows x64，OriginPro 2027。CSV 的 X 为 `time`，Y 依次为 `reference`、`response`，轴标题为「时间 (s)」和「响应量」。数据和绘图文件均为合成样例。
- OriginPilot 在解压目录运行下方命令。故意再次执行同一命令只用于测量已验证复用。
- 对照使用上方固定提交，在独立、初始为空的隐藏 Origin 会话中直接调用 Python `OriginClient.connect(show=False)`，再用 `plot_table`，关键参数为 `kind="line_symbol"`、`x_col="time"`、`y_cols=["reference","response"]`、`show_legend=True`、`style_mode="nature"`。用 `export_graph` 依次导出 PNG、PDF、SVG，PNG 指定 `width=2400`，最后 `save_project`。此次只验证绘图接口，未测试 MCP 连接、认证、对话轮次或整套服务的延迟。
- 两侧使用独立的文件名。用 `inspect` 重开，使用 `audit --png … --svg … --pdf … --expect-layers 1` 核对图像和预期图层。

```powershell
.\origin2027.exe plot .\examples\demo.csv --x time --y reference response --kind line-symbol --xlabel '时间 (s)' --ylabel '响应量' --expect-layers 1 --reuse
.\origin2027.exe inspect .\out\figure.opju
```

## 按使用场景选择

其余项目仅比较公开说明，未作本机性能测试。各项目接口会演进。

| 项目 | 适合的任务 | 本次取舍 |
|---|---|---|
| [Ge-Shun/origin-mcp](https://github.com/Ge-Shun/origin-mcp) · [工具说明](https://github.com/Ge-Shun/origin-mcp/blob/main/docs/tools.md) | MCP 会话，FigureSpec 预检，批处理、峰分析、矩阵和三维图，期刊版心与 DPI | 分析和图型覆盖更广。OriginPilot 聚焦一条命令交图、逐列读回与文件核验。 |
| [youngminsw/Origin-Pro-MCP](https://github.com/youngminsw/Origin-Pro-MCP) | 通过 COM 和 MCP 操作 Origin，亦提供 `origin-pro-cli` | 需要逐步操作工作表或原生拟合时有用。OriginPilot 每个批次使用一个独立实例。 |
| [zhangenrui0427-hue/origin-lab-skill](https://github.com/zhangenrui0427-hue/origin-lab-skill/blob/main/SKILL.md) | CSV、TXT、XLSX、光谱堆叠、修改既有工程和 TIFF 导出 | OriginPilot 的内置数据入口仅接受 CSV。高级定制需要可信脚本。 |
| [angelky7/dsh-origin-bridge](https://github.com/angelky7/dsh-origin-bridge) | dsh 中导入工作站数据、作图与拟合 | OriginPilot 面向能调用本地进程、读取 JSON 的代理。 |

## 代理和重复任务

- `cargo test --locked --test agent_matrix` 覆盖 100 组离线命令组合，检查退出码、单行 JSON 和输出目录。它们不代表 100 次实机作图。
- `.\tools\smoke.ps1 -Exe .\origin2027.exe -AllKinds` 用合成数据实测四种图、文件散列、请求变更、修改同长度文件、重名保护、重开工程、错误图层数和可信脚本。
- 一次 GPT‑6.1 Terra Max 独立操作测试使用中文路径和列名、一个文本列、两个数值系列和一份已有同名文件。它保留旧文件，发现首版图例紧贴末点，另存了修正版本。后续内置绘图调整了 Y 轴留白，对该样例重新绘制并核对。0.3.0 又用 GPT‑6.1 Terra Max 做了一次离线双表测试，错误列名触发预检拒绝，修正后得到预期的两项计划，且能区分空白与正常 PNG。个例不能推导模型成功率。
- `.\tools\benchmark.ps1 -Exe .\origin2027.exe -Trials 5` 每轮用新名称实画一次，随后用同一命令复核同名结果。计时从启动 CLI 到收到标准输出，含进程启动。复用读取本地回执、重新计算四份文件的 SHA-256，跳过 Origin。计时反映重复任务节省的时间，不衡量其他项目的速度。
