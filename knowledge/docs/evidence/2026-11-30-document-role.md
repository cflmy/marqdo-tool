# Knowledge 候选文档角色（issue #14 P2）

Date: 2026-11-30. Branch: `codex/issue-14-document-role`.
Baseline: master `ff6dad4bc2336ff4fee8316d0557d41af4fcff2f`（PR #15）。

## 交付

查询命中新增 additive 字段 `role`，只从现有公开路径约定推导：

| path | role |
|---|---|
| `index.mq.md` | `entry` |
| `index.md` | `index` |
| `log.md` | `log` |
| 其它 `*.mq.md` | `document` |
| 其它 `*.md` | `concept` |
| 无 source path | `unknown` |

- 不新增元数据语法、不读取源码正文、不新增索引；`nature` 仍为 `unspecified`。
- `spec/knowledge.md` §3.1.1 记录 role 语义，§4.1 映射表新增 path→role 行；
  `docs/STATUS.md` 记录实现与测试。
- 测试：`tests/query.rs::hits_expose_entry_navigation_and_concept_roles`
  （index.md / log.md / .md / .mq.md 四类真实 compile/query）。

## 验证（真实执行，Linux x86_64 / glibc 2.43）

输入：CLI 3.0.0-rc.6 merge `afea4f947473ae4cd5688e53a6545cce7f327b2f`，
Bundle `marqdo-stdlib 0.3.0`（tree `sha256:4e47b0ff…`）。

```text
$ MARQDO_BIN=<cli> MARQDO_STDLIB_DIR=<bundle> cargo test --locked --test query
13 passed; 0 failed
```

完整门禁见 PR CI；未创建 release。role 是 agent 导航信息，不是执行/权威性声明。
