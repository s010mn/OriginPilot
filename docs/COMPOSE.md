# 从工作表到可编辑的多层图

`compose` 在一个新的后台 Origin 实例里建立工作簿，按次序计算，再把所选列绑定到一张原生图页。需要两张独立图页时用两个清单和两个输出名。示例均为合成数据。要求 Origin 的 `originpro` 后端，实机验收环境为 OriginPro 2027。无需 SciPy 或 NumPy。

在解压目录用 PowerShell 7 执行。每次运行选择新的输出名。

```powershell
$exe = (Resolve-Path .\originpilot.exe).Path
$argsPlot = @('compose','.\examples\compose.json','--expect-layers','2',
              '--out-dir','.\results','--base-name','response','--timeout','440')
$plan = & $exe @argsPlot --dry-run | ConvertFrom-Json
if ($LASTEXITCODE -or !$plan.ok) { $plan | ConvertTo-Json -Depth 12; return }
$r = & $exe @argsPlot | ConvertFrom-Json
if ($LASTEXITCODE -or !$r.ok) { $r | ConvertTo-Json -Depth 12; return }
$r.result.verification | ConvertTo-Json -Depth 10
& $exe inspect .\results\response.opju --rows 3
```

预检解析列名、步骤依赖和布局。模型是否安装、能否收敛、有没有峰和真实图页样式要在实机验证。只打开可信工程。`inspect --rows N` 返回各工作表前 N 行和各矩阵的前 N 行、映射与尺寸，结果位于 `result.samples`。省略参数不返回单元格。N 为 1 至 100000。抽查总量限 20 万格和 8 MiB，矩阵读取上限为每张矩阵表 200 万格。命令输出可能含原始数值，留在本机。

## 清单

UTF-8 JSON 文件最多 1 MiB。最小例子如下。

```json
{
  "tables": {"run": {"csv": "relaxation.csv", "columns": ["time","raw"]}},
  "layers": [{
    "xlabel": "Time (s)", "ylabel": "Voltage (V)",
    "plots": [{"kind": "scatter", "table": "run", "x": "time", "y": "raw"}]
  }]
}
```

- `tables` 给 1 至 16 份 CSV 起名。也可写 `"run":"relaxation.csv"` 导入全部数值列。路径相对清单，表头唯一，按原样引用，至少选两列，合计至多 200 万个有限数值。
- `steps` 可省略，最多 32 步。每步读取 `table` 中已有的列，后续步骤和图层可以直接引用计算列、峰表和拟合统计列。拟合参数列的预检只识别在初值、固定值或界限中显式声明的参数。表和步骤名称以英文字母开头，后接字母、数字或下划线，最长 24 字符，忽略大小写后唯一。原始列不会覆盖。
- `layers` 按绘制顺序列出 1 至 9 层。每层含 1 至 32 项 `plots`。不同的表、不同长度的曲线可共用同一层。输入列、计算列、峰表、参数表均保存在工程里。重开后逐列比较，检查对象数、轴和矩阵数值。计算列为静态快照，修改数据后需重新执行。

## 计算步骤可以自由组合

[非线性拟合、扣背景和残差示例](../examples/compose.json) 中，第一步 `{"op":"transform","name":"clean","table":"run","y":"raw","subtract":"drift"}` 在原表新增 `clean`。可选 `subtract` 同表列名、`scale` 倍数和 `offset` 常量，按 `(y - subtract) * scale + offset` 计算，默认分别为 0、1、0。最后可用 `smooth` 指定居中移动平均的点数，0 关闭，正奇数不超过 501，端部缩短窗口。

```json
{"op":"fit","name":"model","table":"run","x":"time","y":"clean",
 "model":"ExpDec1","initial":{"t1":3},"lower":{"t1":0}}
```

通过 Origin [NLFit](https://docs.originlab.com/originpro/classoriginpro_1_1analysis_1_1NLFit.html) 调用本机安装的单自变量显式模型。`model` 是函数名，参数名区分大小写，按模型定义填写。`initial`、`fixed`、`lower`、`upper` 分别指定初值、固定值和上下界，均可省略。不要同时初始化和固定同一参数。至少三对观测，X、Y 均有变化。当前为无权最小二乘。预测使用活动拟合会话的 [fit()](https://docs.originlab.com/labtalk/ref/fit-func/)。只接受状态 100 或 101、点数一致且重算残差平方和相符的结果。

原表追加 `model_fit` 和 `model_residual`（观测减预测）。新表 `model` 含 `param_参数名`、`r_squared`、`rmse`、`sse`，RMSE 分母为观测数。`result.verification.steps.model` 包含 `parameters`、`iterations`、`status` 和统计量。收敛无法证明选对模型或找到全局最优。请检查残差、量纲和约束。

[峰测量示例](../examples/peaks.json) 可独立使用，或接在变换、拟合后。

```json
{"op":"peaks","name":"pk","table":"scan","x":"energy","y":"counts",
 "baseline":"endpoints","edge_points":3,"smooth":3,
 "min_height":0.15,"windows":[[0.4,3.8],[4.0,7.6]]}
```

- X 严格递增。`baseline` 取 `zero`（默认）、`linear`（`slope` 与 `intercept`，默认 0）、`endpoints`（首尾各 `edge_points` 点的 X、Y 均值连线，默认各 1 点），或同表的基线列名。
- 扣基线后按 `smooth` 平滑，找正的内部极大值。`min_height` 为峰高下限。按 X 单位指定 `min_distance`，`max_peaks` 限制数量，按高度择优、按 X 输出。可用有序的 `windows` 指定各峰范围，各取一个最高峰。未给窗口则以两端和相邻峰间谷底分区。
- 原表新增 `pk_baseline`、`pk_corrected`、`pk_smoothed`。表 `pk` 和 `result.verification.steps.pk.peaks` 返回 `x`、原始 `y`、平滑校正后 `height`、`left`、`right`、`area` 和 `fwhm`。面积按未平滑的校正信号作有符号梯形积分，边界线性插值。半高宽按平滑信号最近的两侧半高交点线性插值。无交点会报错。算法在 Origin 内置 Python 中运行，未调用 Peak Analyzer，不作重叠峰解卷积。

## 图层与三维数据

- 顶层可选 `"style": "publication"`（二维默认）或 `"classic"`（0.5.0 原有 Arial 外观），命令行 `--style` 优先级高于清单字段。默认 `publication` 为二维层应用闭合四框 `0.70 pt` 黑边、左下 `4.5 pt` 向内主刻度、无网格线、严格置入框内的透明无框图例（回执 `verification.legends_inside` 核验）、非负自动轴下界吸附 `0`（不改写显式 `xlim`/`ylim` 或远离零点的区段）、常规 `Times New Roman` 刻度、中文自动 `\f:SimSun(...)` 混排以及克制学术色板与 `0.60 pt` 细黑边柱体。三维曲面、等高线与三维散点默认沿用 `classic` 原生模板，显式请求 `publication` 会在 `--dry-run` 报错。
- 常规布局用顶层 `columns` 指定 1 至 3 列，最多 3 行。或给每层写 `"rect":[15,9,79,31]`，即相距页面左、上边缘的位置以及宽、高，单位为页面百分比，图框不得重叠。为刻度、图例和标题留白。`title` 指定面板标题，`xlabel`、`ylabel` 指定轴标题，`xlim`、`ylim` 用递增的两个数指定范围。`show_x_labels:false` 可在共享 X 的堆叠上层隐藏下轴刻度数字（仅二维层有效）。`zero:true` 增加单独的零参考线。`legend` 控制图例。
- 顶层 `share_x:true` 统一全部图层的 X 范围，或仅给相关层相同的 `"x_group":"time"`。同组显式范围必须一致。这是在绘制时对齐范围，后续交互缩放各层独立。
- 二维 `plots` 每项填 `table,x,y,kind`。`kind` 可用 `line`、`line-symbol`、`scatter`、`column`。可选 `color`（#RRGGBB）、`label` 图例名、`size` 点大小（1 至 48）、`dashed:true` 虚线、`annotate` 数值标签列名（最多 100 行）。首层散点或点线图可用 `yerr` 指定对称正误差列，各误差系列 X 一致。
- [三维示例](../examples/surface.json) 另填 `z` 列名、`zlabel` 和可选 `zlim`。单独一层一个对象。均匀完整的网格用 `surface` 或 `contour`，按 Y 行、X 列升序创建矩阵，保留原始 XYZ 表并逐格复核。`contour` 只有 X、Y 轴，不用 `zlabel` 和 `zlim`。非均匀或散乱点用 `scatter3d`，不会自动插值。`result.verification.xyz` 给出极值位置，`matrix` 给出尺寸和坐标映射。三维 SVG 可能内嵌位图，`RASTER_3D` 提醒查看实际 PNG 和工程，不能宣称纯矢量。
- 对无限制的定制需求，使用可信的 `run-py` 脚本与 `export_graph(gp)`。先检查内置 Python 依赖，不要预设有 NumPy。务必目视核对坐标、单位、图例和遮挡。
