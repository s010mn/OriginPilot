# 同一份 CSV，在 OriginPro 2027 上能交付什么

目标任务是把两列数值绘成共用一套坐标轴的折线加点图，交付可编辑工程，并让没有桌面控制权的代理能判断结果。先看[合成输入](../examples/demo.csv)和原始 PNG。两张图均由本机 OriginPro 10.400137 直接导出，分辨率为 2400 × 1701。

| OriginPilot 0.2.0 | [Ge-Shun/origin-mcp 的 OriginClient](https://github.com/Ge-Shun/origin-mcp/tree/effedffb9f7f4ed73ae7c2e35244e5fc6bef4292) |
|---|---|
| ![OriginPilot 示例图](demo.png) | ![OriginClient 示例图](comparison.png) |
| [放大查看](demo.png) | [放大查看](comparison.png) |

两边都导出了 OPJU、PNG、PDF、SVG。在各自独立的新 Origin 实例中用 `inspect` 只读重开两个 OPJU，都读到 9 行、3 列、1 个图层、2 条曲线。OriginPilot 在绘图时还将重开的三列与输入逐项比对。对照工程只查了结构。

在本例中，右图的红线末段穿过图例中的 Response 字样。左图按序列数给图例预留了纵向空间。右图使用 `nature`，左图采用内置样式，两边均未手调。换模板、数据或布局后结果可能不同。对两个文件运行同一套离线检查，均返回 `review`。右图有 `LINE_OVER_LEGEND` 和 `LEGEND_AXIS` 估计，左图为 `LEGEND_UNCHECKED`。自动检查无法可靠判定所有图例遮挡，需要看 PNG。

## 复现条件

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
| [youngminsw/Origin-Pro-MCP](https://github.com/youngminsw/Origin-Pro-MCP) | 通过 COM 和 MCP 操作 Origin，亦提供 `origin-pro-cli` | 需要逐步操作工作表或原生拟合时有用。OriginPilot 每次绘图使用单独实例。 |
| [zhangenrui0427-hue/origin-lab-skill](https://github.com/zhangenrui0427-hue/origin-lab-skill/blob/main/SKILL.md) | CSV、TXT、XLSX、光谱堆叠、修改既有工程和 TIFF 导出 | OriginPilot 的内置数据入口仅接受 CSV。高级定制需要可信脚本。 |
| [angelky7/dsh-origin-bridge](https://github.com/angelky7/dsh-origin-bridge) | dsh 中导入工作站数据、作图与拟合 | OriginPilot 面向能调用本地进程、读取 JSON 的代理。 |

## 代理和重复任务

- `cargo test --locked --test agent_matrix` 覆盖 100 组离线命令组合，检查退出码、单行 JSON 和输出目录。它们不代表 100 次实机作图。
- `.\tools\smoke.ps1 -Exe .\origin2027.exe -AllKinds` 用合成数据实测四种图、文件散列、请求变更、修改同长度文件、重名保护、重开工程、错误图层数和可信脚本。
- 一次 GPT‑6.1 Terra Max 独立操作测试使用中文路径和列名、一个文本列、两个数值系列和一份已有同名文件。它保留旧文件，发现首版图例紧贴末点，另存了修正版本。后续内置绘图调整了 Y 轴留白，对该样例重新绘制并核对。一次任务不能推导模型成功率。
- `.\tools\benchmark.ps1 -Exe .\origin2027.exe -Trials 5` 每轮用新名称实画一次，随后用同一命令复核同名结果。计时从启动 CLI 到收到标准输出，含进程启动。复用读取本地回执、重新计算四份文件的 SHA-256，跳过 Origin。计时反映重复任务节省的时间，不衡量其他项目的速度。
