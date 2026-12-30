# 透明图例会遮住刻度或数据吗？

[OriginPilot 的默认样式](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/assets/figures.py#L120-L129)把 `legend.background` 设为 0。[OriginLab 对该值的定义](https://docs.originlab.com/labtalk/ref/graphic-objs/)是无背景。图例的文字和示例线仍可能遮住数据。散点落在两行之间的空白处，或恰好落在笔画下，都会与图例外框相交。外框只能定位疑点。

## 在二维图中能读到什么

| 对象 | 原生接口和单位 |
| --- | --- |
| 图例与文字 | [LabTalk 把 Legend 当作文本标签](https://docs.originlab.com/labtalk/guide/creating-and-accessing-graphical-objs/)。`x,y` 为中心，`dx,dy` 为宽高，均用轴单位。`left,top` 是左上角的页面像素坐标。[Origin C 的 GraphObject](https://docs.originlab.com/originc/ref/graphobject/) 用页面逻辑单位给出 `Left, Top, Width, Height`。 |
| 显示条件 | [对象属性](https://docs.originlab.com/labtalk/ref/graphic-objs/)中，`attach` 区分页、图层和轴刻度，`rotate` 以度计。`show` 表示显示或隐藏，`clip` 决定是否跟随图层裁剪。`pageRect$` 也能读出矩形，文档只举了像素为例，使用前需确认单位。 |
| 绘图区 | [图层框](https://docs.originlab.com/labtalk/ref/layer-obj/)的 `left,top` 从页面左上角量起，和 `width,height` 共用 `layer.unit`。单位可为页面或关联图层的百分比、英寸、厘米、毫米、像素或磅。[页面宽高](https://docs.originlab.com/labtalk/ref/page-obj/)以点数（dots）计，分别除以 `resx,resy` 得英寸。 |
| 刻度与标签 | [GetAxisTickData](https://docs.originlab.com/originc/ref/axisobject-getaxistickdata/) 可取主、次、特殊刻度的数值数组，未给出逐标签像素框。[单轴 showlabel](https://docs.originlab.com/labtalk/ref/layer-axis-obj/) 标注为 2020。[标签属性](https://docs.originlab.com/labtalk/ref/layer-axis-label-obj/)的偏移按字号百分比计，旋转用度，`labeln.pt` 用磅，标注为 2024b，单行可省略 `n`。重叠标签还可[自动隐藏](https://docs.originlab.com/origin-help/axesref-ticklabels/)。 |

## SVG 能定位到哪一步

[审计器](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/src/audit.rs#L482-L528)用 `mask` 下的 `rect` 推定图层框。图例候选必须是 `fill="white"` 的矩形 `polygon`，带非空且不含点号的 `olab:scope`，面积大于 [4000](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/src/audit.rs#L18) 平方用户单位。若透明图例未导出这种形状，整页又无其他候选，审计会报 [LEGEND_UNCHECKED](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/src/audit.rs#L1740-L1748)。多层图中，[找到一个候选](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/src/audit.rs#L1602-L1655)就会把全页图例标为 `estimated`。其中 `LEGEND_PLOT` 只查图例之前绘制的同层圆点。`LEGEND_AXIS` 查同层轴线，不能证明刻度文字被遮住。

没有白底时，若 SVG 仍保留文字，[图例文字可能按普通文本分组](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/src/audit.rs#L705-L724)，[刻度标签可由 `TickLabel` 标记识别](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/src/audit.rs#L1411-L1415)。[文字框](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/src/audit.rs#L1487-L1523)由本机字形边界估算，框相交可触发 [BOX_HIT](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/src/audit.rs#L1566-L1575)。按 [SVG 2 的包围框规则](https://www.w3.org/TR/SVG2/coords.html#BoundingBoxes)，文字按完整字格计算，框内包含空白。判断遮挡还要看[绘制顺序、可见性与透明度](https://www.w3.org/TR/SVG2/render.html)。

## 尚需实机核对

[仓库实测记录](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/docs/COMPATIBILITY.md#L3-L11)覆盖 OriginPro 2027 的导出。本次只查文档和源码。可用同一张图把图例分别移到刻度、散点和空白处，比较透明与白底导出。先核对[导出边距](https://docs.originlab.com/user-guide/publishing-and-export/)和 [viewBox 到 PNG 像素的映射](https://github.com/s010mn/OriginPilot/blob/681c10ae38f0951b39a09f18a3fb1ce72ec42b35/src/audit.rs#L1281-L1295)。若嵌套了 [SVG 变换](https://www.w3.org/TR/SVG2/coords.html)，还要把各对象换算到同一坐标系，再看成图中的笔画和示例线盖住了哪里。旋转文字、[文字转路径](https://docs.originlab.com/origin-help/simple-expgraph-dailog/)及旧版导出的对象标记仍待验证。
