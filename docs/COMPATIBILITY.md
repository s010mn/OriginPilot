# Origin 版本与实测范围

CLI 版本为 0.5.0。发行包中的 `originpilot.exe` 和 `origin2027.exe` 是同一个程序。Windows x64 通过 `Origin.Application` 创建后台实例，使用系统已注册的 Origin。`--engine` 选择这个实例内的 Python 接口，不能切换或重注册安装版本。

| Origin 版本 | 默认接口 | 本次证据 |
|---|---|---|
| 2027，实测 `@V=10.400137` | `originpro` | Windows x64、OriginPro、内置 Python 3.14.6 实机。保存 OPJU，导出 PNG、PDF、SVG，只读重开并核对数据。 |
| 2021、2021b 至 2026 系列 | 优先 `originpro`，导入失败或缺必要入口时尝试 `PyOrigin` | 版本选择测试。没有各版实机记录。 |
| 2020、2020b | `PyOrigin` | 强制用该接口在 2027 实机完成双图批次与读回。旧版只做过路由及 Python 3.7 语法测试。 |
| 早于 2020 | 拒绝 | 内置运行器要求 `@V >= 9.7`。 |
| 比实测版本更新 | 依照可用接口尝试 | 未验证。 |

[OriginLab 对 2020b 与 2021 接口的说明](https://my.originlab.com/forum/topic.asp?TOPIC_ID=46205)给出了这条分界。旧版路线直接调用 [PyOrigin](https://docs.originlab.com/python/pyorigin/global-functions/createpage/) 创建工作簿和图页，使用 [Load 的只读标志](https://docs.originlab.com/python/pyorigin/global-functions/load/) 重开。两条路线都要求有可用的嵌入式 Python、Origin COM 和原生图形导出功能。具体补丁、许可证、模板和字体可能影响结果。Windows 版本兼容性以 [OriginLab 说明](https://www.originlab.com/index.aspx?go=suppport&pid=1862)为准。

## 按操作选择接口

`compose` 和 `inspect --rows` 需要 `originpro`，本次只验收了 2027。拟合还取决于内置 NLFit 与所选模型，三维图取决于对应图形模板。请在目标机器上执行 `tools/compose.ps1` 核实。只有 PyOrigin 时仍可使用普通 CSV 绘图和基础工程检查。

`calibrate` 与 `revise` 需要 `originpro`。标定还要有 [LinearFit](https://docs.originlab.com/originpro/classoriginpro_1_1analysis_1_1LinearFit.html) 和完整的分图层与 SVG 导出支持。两条命令只在 2027 上通过实机验收。只有 PyOrigin 的安装返回 `engine_unavailable`，不会回退成近似图。`inspect` 中的轴和图元明细取决于实际接口，`layers:null` 表示该图页缺少细节，仍可查看 `plot_counts` 和工作表结构。

普通散点图的双侧误差棒已在 2027 分别强制使用 PyOrigin 和 originpro 验证。低层接口中每列 Y 和自己的误差列相邻写入，避免挂到另一组信号。双侧误差棒需要 Origin 保留原生 SVG 图层、绘图对象和端帽。遇到不认识的结构，程序会停止发布。旧版本上的字段、模板和导出结构须用实际安装确认。[复现科研图与改稿](RESEARCH.md#用发行包重跑)。

## 在新机器上验收

先完成 Origin 首次启动和授权。解压 ZIP，在包目录用 PowerShell 7 执行。可使用新建的本地目录。保留原始文件和已有项目。

```powershell
$exe = (Resolve-Path .\originpilot.exe).Path
& $exe doctor --timeout 300
.\tools\smoke.ps1 -Exe $exe -AllKinds -Timeout 480
```

`doctor` 读到的版本对应后台 COM 实例。`result.engine` 表示实际选中的接口，`tested-family` 代表 10.4 系列，`unverified` 表示未覆盖的系列。该标志仅说明测试范围。请以当前机器的完整验收结果为准。`smoke.ps1` 使用合成数据和全新目录，核对中文路径、四种图型、重开工程、文件散列、批量重用、篡改和同名保护。检查最终 `OK` 和打开 PNG 看图例、曲线、坐标与单位。测试会在目录中保留一份故意损坏的副本。

只在需要定位接口差异时使用 `--engine originpro` 或 `--engine pyorigin`。`doctor`、`plot`、`batch`、`inspect` 和 `run-py` 都接受这两种选择。执行中发生错误时不会自动换接口重跑。要单独验收低层接口，用 `.\tools\smoke.ps1 -Exe $exe -Engine pyorigin -AllKinds`。

兼容接口覆盖内置绘图、批量制图及工程检查所用的操作。它不会为其他脚本安装或模拟整个 `originpro` 包。随附 `curve.py` 用了该包，低层接口的验收会跳过此脚本。无论是否安装 Origin，`scan`、`audit`、`doc` 和 CSV 预检均可离线使用。

若失败，保留错误码、实际版本、接口、失败步骤及最小合成复现。不要公开本地全路径、原始研究数据或完整回执。不要为通过检查取消只读打开、文件格式或数据核对。
