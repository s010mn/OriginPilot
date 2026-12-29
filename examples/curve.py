"""在 Origin 内绘制可编辑曲线。export_graph 由 origin2027 注入。"""
import originpro as op

sheet = op.new_sheet("w", lname="Series")
sheet.from_list(0, [0, 1, 2, 3, 4], lname="Time", axis="X")
sheet.from_list(1, [0.0, 0.5, 0.75, 0.875, 0.9375], lname="Response", axis="Y")
graph = op.new_graph(lname="Response")
layer = graph[0]
curve = layer.add_plot(sheet, colx=0, coly=1, type="y")
curve.color = "#155CA4"
layer.rescale()
layer.axis("x").title = "Time (s)"
layer.axis("y").title = "Response"
op.lt_exec("legend -r;")
export_graph(graph)
