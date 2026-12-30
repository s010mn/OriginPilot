# 重开 OPJU 后能核实哪些数据绑定

`compose` 能核对主图元的原生类型，也会比较保存前后的数据集名和图元引用。**要证明图元使用了清单指定的列，还需从重开的图元反查来源，再与清单逐项比较。** 例如，若绘图时把 A 组的 X 错接到数值相同的 B 组 X，保存前后图元记录和整表数据都可以一致。

## 现有检查

[运行器](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/assets/runner.py#L265-L278)只读重开 OPJU 后，[核对工作表名、尺寸、列长名称和逐列数值](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/assets/operations.py#L130-L142)，再比较[图元数量与保存前的图页记录](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/assets/compose.py#L318-L328)。[图元记录](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/assets/figures.py#L208-L249)中的 `ref` 标识图页、图层和图元序号，见 [OriginLab 发布的 originpro 1.1.15](https://pypi.org/project/originpro/1.1.15/) 中 `graph.py` 第 309 行。[GetDatasetName](https://docs.originlab.com/python/pyorigin/classes/dataplot/) 返回关联数据集名。[检查两者非空](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/assets/compose.py#L214-L228)能确认图元有引用和关联名称。即使两者都与保存前相同，各轴的来源仍可能和清单不符。

| 核对项 | 官方接口能读到什么 | 当前代码查到哪里 |
|---|---|---|
| 原生类型 | [`get … -pt`](https://docs.originlab.com/labtalk/ref/get_options_for_bar_and_column_plots/) 返回[类型 ID](https://docs.originlab.com/labtalk/ref/plot-type-ids/)。201 表示散点，231 表示 Y 误差棒。103 曲面可用 XYZ 或矩阵。 | [按清单逐项核对主图元和零线](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/assets/compose.py#L231-L253)。误差棒占下一项，代码跳过预期类型检查。其独立图元的实际返回值仍需实测。 |
| 工作表列 | 在目标图层按图元序号用 [`range -wx/-wy/-wz`](https://docs.originlab.com/labtalk/guide/range-notation/) 分别取 X、Y、Z 源范围。用 `getPage()$`、`getLayer()$` 查簿名、表名。用 [`NameOf`](https://docs.originlab.com/labtalk/ref/nameof-func/) 比较实际源列与清单指定列的内部数据集名。 | [建图时指定列](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/assets/compose.py#L69-L80)，重开后未按轴反查。 |
| Y 误差棒 | [`plotdata(i, YE)`](https://docs.originlab.com/labtalk/ref/plotdata-func/) 按活动图层的图元序号取 Y 误差数据。仅比数值无法区分同值列。[Errof](https://docs.originlab.com/labtalk/ref/errof-func/) 要求误差列相邻，不能据此认定归属。 | [重开前](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/assets/runner.py#L183-L196)核对首层 [SVG 上下端帽](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/assets/intervals.py#L65-L110)，重开后未核对每个主图元对应的误差列。 |
| 矩阵 | [`range -w`](https://docs.originlab.com/labtalk/guide/range-notation/) 对三维图可返回 Z 列或矩阵对象。可核对[矩阵对象的数据集名和数值](https://docs.originlab.com/python/pyorigin/classes/matrixobject/)，再读 [`xymap`](https://docs.originlab.com/originpro/classoriginpro_1_1matrix_1_1MSheet.html) 的 X 起止值和 Y 起止值。 | [检查首簿首表首个矩阵的值、映射和长名称，以及色标是否存在](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/assets/compose.py#L347-L361)，未从曲面或等高线反查矩阵身份。 |

## 还需实机验证

[官方文档](https://docs.originlab.com/labtalk/guide/range-notation/)将 `-wx`、`-wz` 标为 Origin 9.0 SR0 起可用。[仓库仅记录了 OriginPro 2027 的 compose 实测](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/docs/COMPATIBILITY.md#L5-L18)。这里用 originpro 1.1.15 查源码，不能据此推断实测环境的包版本。本次未运行 Origin。

可用两组同值异列的误差数据交换绑定，验证 Origin C 能否从主图元的 [GetDataRange](https://docs.originlab.com/originc/ref/dataplot-getdatarange/) 取到含误差列的 XYRange，再用 [GetErrColumn](https://docs.originlab.com/originc/ref/xyrange-geterrcolumn/) 区分来源。另用两份同值矩阵交换来源，分别验证曲面和二维等高线返回的对象。若只能读到数值，列或矩阵身份仍未证实。
