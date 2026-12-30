# GitHub Issues

在 [OriginPilot 的公开议题](https://github.com/s010mn/OriginPilot/issues) 中记录问题与规格。只发布可公开的信息。私有数据、原始日志和盲测材料留在本地。

## Conventions

在仓库目录中用 `gh issue` 操作，先用 `git remote -v` 核对仓库。发布前用 `gh issue list --state all --search "关键词"` 查重。用 `gh issue create --title "标题" --body-file <file>` 建票，用 `gh issue view <number> --comments` 阅读上下文。用 `gh issue edit` 更新标签。

**PRs as a request surface: no.**

## Wayfinding operations

- 地图是一条带 `wayfinder:map` 标签的议题。正文索引已决事项。每张决策票各用一个原生子议题，正文只写问题，类型标签从 `wayfinder:research`、`wayfinder:prototype`、`wayfinder:grilling`、`wayfinder:task` 中选一个。
- 先建票，再调用 `gh api --method POST repos/{owner}/{repo}/issues/<map>/sub_issues -F sub_issue_id=<child-id>` 建立父子关系。
- 用 `gh api --method POST repos/{owner}/{repo}/issues/<child>/dependencies/blocked_by -F issue_id=<blocker-id>` 添加前置票。路径用议题编号，参数用对应议题的数字数据库 `id`。
- 按地图顺序查询 `gh api --paginate repos/{owner}/{repo}/issues/<map>/sub_issues`。选第一张仍开放、无人认领且前置票都已关闭的子议题。必要时查该票的 `dependencies/blocked_by`，逐条核对状态。
- 先用 `gh issue edit <number> --add-assignee @me` 认领并回读，再处理。结论写入该票评论，关闭后在地图的 `Decisions so far` 中用票名链接和一句摘要索引。更新前先重读地图，保留其他会话的改动。
