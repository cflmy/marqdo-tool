# Knowledge 首轮检索质量口径（issue #14 P3）

Date: 2026-11-30. Branch: `codex/issue-14-quality-metrics`.
Baseline: master `90d5d3d2fb11f598c898ed536b86e6d064d0b878`（PR #16）。

## 交付

- `tests/quality.rs`：固定 5 文档 fixture + 5 个唯一标题查询，计算 hit@1、hit@3、
  MRR、navigation role、stale 拒绝/快照标记，并输出一行
  `QUALITY_METRICS {json}` 供 CI 日志归档。
- `docs/QUALITY.md`：指标定义、首轮取值、边界（非生产基准、不宣称召回/延迟门槛）。
- `docs/STATUS.md` 记录实现与证据位置。

## 真实执行（Linux x86_64 / glibc 2.43）

```text
$ cargo test --locked --test quality -- --nocapture
QUALITY_METRICS {"fixture_documents":5,"hit_at_1":5,"hit_at_3":5,"mrr":1.0,
 "navigation_role":"index","queries":5,"stale_marked_with_snapshot":true,
 "stale_refused":true}
test first_round_quality_metrics_on_the_fixed_fixture ... ok
```

指标只对固定 fixture 生效；没有声称生产语料召回、延迟、RSS 或大规模基准。
`.mq.md` Analysis 索引与语义通道质量仍由各自测试/#55 §15 冷启动评估跟踪。
未创建 release；未改 CLI/其它组件。
