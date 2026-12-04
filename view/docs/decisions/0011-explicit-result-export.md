# ADR-0011 显式发行一次终态结果

- 状态：Accepted，实施与验证状态见 [STATUS](../STATUS.md)。
- 规范：[RFC-VIEW-0001 完整阅读与导出](../architecture/RFC-VIEW-0001-complete-reader.md)
- 本决策更新 ADR-0005 的可导出内容。普通导出及 Live 结果导出共用文档模型、渲染器和打包核心。

唯一执行入口仍为 `POST /api/runs`。用户可在当前会话的终态 Job 有效期内选择一次结果，明确确认后由 `POST /api/exports` 返回静态 ZIP。该路由验证当前来源、会话和字段选择，将有界不可变的数据交给渲染器。结果随 Job 过期，下载完成的文件由用户保管。

外部调用方可使用 `export --observation FILE --run-id ID` 导出一次已完成的可信快照。它通过同一 decoder 验证快照，
并与当前文稿的 Analysis、顶层函数和生产者绑定。这个入口只读取已有运行，默认省略可能敏感的非标量返回值。
Live ZIP 继续使用已有会话和确认机制。两条导出入口的返回值呈现和静态打包共用实现。
