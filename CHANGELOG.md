# 更新记录

## 0.6.1

- 默认 `publication` 版式在 `plot`、`batch` 与二维 `compose` 未显式指定范围时自动将非负物理量坐标轴吸附至 `0` 起步（消除 Origin 自动缩放留下的负边距悬空，且不压扁如 `49.4–50.0` 等远离零点的量程）；非负柱状图纵轴强制贴零。`calibrate` 在 `publication` 模式下同样防止非负纵轴下界出现负值并将图例稳妥置入左上框内空白处。
- `run-py` 注入的 `pub` 助手新增 `pub.clamp_zero(layer, x=..., y=..., column=...)`、`pub.vline(layer, x, ...)` 与 `pub.hline(layer, y, ...)`，确保阈值和特征参考虚线严格贯通上下或左右全框边框线，杜绝半空截断。
- 强化“图例一律置入图框内部”约束：`pub.legend(layer, small=..., pos=...)` 支持 `"tr"` / `"tl"` / `"br"` / `"bl"` 或 `(rx, ry)` 比例定位并按图例实测半宽半高严格夹紧在坐标框内；`export_graph` 在 `originpro` 后端自动核验全部二维图层图例边界，并在回执 `result.verification.legends_inside`（及越界层列表 `legends_outside`）中显式报告。

## 0.6.0

- 将二维论文默认版式 `publication` 设为 `plot`、`batch`、`calibrate` 与二维 `compose` 的默认外观，并保留 `--style classic`（以及清单中的 `"style":"classic"`）回退 0.5.0 原有 Arial 与色板。
- 默认 `publication` 版式采用克制学术双主色与扩展色序（`#0A6DAF`、`#A72061`、`#059244`、`#AC5326`、`#926AAD`、`#767676`）、单柱柔蓝 `#4A89BC` 与分组轻灰/柔蓝柱体加 `0.60 pt` 细黑边、闭合四边 `0.70 pt` 黑框、仅左与下 `4.5 pt` 向内主刻度、无网格线、透明无框图例、常规字重 `Times New Roman` 刻度，以及中英文混排标题/图例自动按汉字连续段包裹 `\f:SimSun(...)` 并在写入与重开后双重校验。
- `compose` 新增图层级 `show_x_labels`（布尔值，用于在多层堆叠中隐藏上层 X 刻度数字）与顶层 `style` 字段。三维曲面、等高线与三维散点默认沿用 `classic` 原生模板，显式请求 `publication` 或 `show_x_labels` 时在 `--dry-run` 阶段拒绝。
- `run-py` 宿主命名空间新增同源 `pub` 辅助对象（`pub.colors`、`pub.bar_fills`、`pub.text(s)`、`pub.axes(layer)`、`pub.legend(layer)`、`pub.column(layer, curve, index, total)`），方便自定义脚本与内置命令共用同一套出版版式。
- `PyOrigin` 后端隐式默认时自动安全降级至 `classic` 并在 `verification.style_fallback` 注明，显式传入 `--style publication` 时返回 `unsupported_style`。修复 `runner.py` 误差棒校验覆盖 `verification` 字典的问题。

## 0.5.0

- 新增 [compose](docs/COMPOSE.md)。组合多表计算、原生 NLFit、残差、峰位与半高宽、面积、数值标注、误差棒、共享坐标范围和自定义图层位置。重开后同时核对各图元的原生类型编号（`type_id`）、数据集与范围引用。
- 原生矩阵曲面和等高线在保存后检查每个值、XY 映射、矩阵长名与色标对象存在性，避免只读重开时触发 OriginPro 2027 读取 `spectrum1.title$` 的 `ok.dll` 异常。散乱 XYZ 支持直接绘制三维散点。二维与三维坐标轴、刻度及面板标题统一使用 Arial。图层审计能区分位图三维视图与缺层，明确标记待人工复核的导出。
- COM 请求在保存、导出、重开和核验前分别记录私有实例身份与阶段。接口异常时，已确认身份的实例仍能收到正常退出请求。超时只结束工作进程，不能保证 Origin 自身退出。
- 新增 `inspect --rows N`，显式抽查可信 OPJU 的工作表和矩阵，包装器回执读取统一设 16 MiB 上限。附合成数据、三个清单、实机复现脚本、更新后的技能和[盲测结果](docs/TRIALS.md)。

## 0.4.0

- 新增 `calibrate`。用 1 至 4 组观测绘制原生双面板标定与残差图，分别核对 Origin 回归、重开后的数据和误差棒端点。拟合与残差写入静态列。
- 新增 `revise`。在可信 OPJU 副本中改轴标题、范围或单个图元颜色，核对保存后的指定改动与工作表内容。高层接口下 `inspect` 给出图页、轴、数据集及颜色。
- `plot` 和 `batch` 支持按列配对的逐点对称 Y 误差棒。缺少上侧或下侧端点时停止发布。
- 附带[实机任务和结论](docs/RESEARCH.md)、合成 CSV、独立几何验算、PowerShell 复现脚本与新版代理技能。标定和改稿在 2027 的 originpro 接口上测试。

## 0.3.0

- 支持批量绘制、逐份加载、整批核验后发布和逐文件校验复用。异常退出时等待私有进程结束的能力受 COM 状态和超时限制。
- 增加可选折线误差控制。原表和显示表均写入 OPJU，保存后分别核对。
- 加入 `scan` 和 `scan --jsonl`，离线检查多张 PNG，损坏或空白文件不会吞掉同一批的其他结果。
- 引入版本中立的 `originpilot.exe`。保留 `origin2027.exe` 和旧命令。目标为 Origin 2020 起的版本，2027 上已验证 originpro 与 PyOrigin 两条路线。历史版本待实测。
- 拒绝破损的 CSV 引号、过大输入与未知清单字段。更新技能、复现实验与本机验收脚本。

## 0.2.0

首个独立分发版本。保留可执行文件名 `origin2027.exe`。

- 新增 `doctor`、`plot`、`inspect`，支持中文 CSV、列选择、四类图和离线预检。
- 绘图和脚本使用独立实例，取消清理桌面工程和自动确认通用弹窗。桌面 LabTalk 限于诊断。
- 保存后重开工程，内置绘图逐列核对数值和曲线数。使用独立暂存目录，发布时拒绝覆盖，支持显式 `--reuse`。
- 为图例预留纵向空间。无法识别图例时提示复核。新增可安装的代理技能、合成样例、离线测试与实机验收脚本。

迁移旧脚本时，读已有文件用 `ORIGIN2027_DEST_DIR`，写入新图用 `export_graph(gp)`。`ORIGIN2027_OUT_DIR` 仅在本次运行期间存在。
