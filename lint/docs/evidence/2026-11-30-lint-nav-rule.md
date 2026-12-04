# Lint 入口导航规则（issue #13 P2 补充）

Date: 2026-11-30. Branch: `codex/issue-13-entry-navigation`.
Baseline: main `a9c48ed65776343b55c4ef6acab9fff5d0f6dff2`（PR #16）。

## 交付

新增 `MQD-NAV-001`（catalog 27 → 28，`info`，默认门槛不变）：

- 只对 `index.mq.md` 入口生效：若入口 import 的 resolved 模块没有任何
  Markdown reference 指向它，则提示导航缺口；非入口文件（可能只为调用而 import）
  不检查。
- 规则只读公开 Analysis 3（`relative_path`、`imports[].resolved`、
  `references[].target_module`）；不解析 Markdown、不新增元数据/索引。
- 单测：入口无链接→1 条；入口有链接→0 条；非入口→0 条。
- `docs/RULES.md`、`tests/cli.rs` 规则数同步。

## 验证（真实，Linux x86_64 / glibc 2.43）

输入：CLI 3.0.0-rc.6 merge `afea4f947473ae4cd5688e53a6545cce7f327b2f`，
Bundle `marqdo-stdlib 0.3.0`（tree `sha256:4e47b0ff…`）。

```text
cargo fmt --check / clippy -D warnings                  PASS
cargo test --locked                                     69 passed, 0 failed
check-no-legacy / package-tool                          PASS
真实 Tool install → lint examples/nested/inventory.mq.md --format json
  → exit 0, 0 diagnostics；tool remove PASS
```

## 边界 / 未验证

- 规则为 info，不改变现有失败门槛；入口导航只是“可跟随”的信息，不推断权威性。
- 跨文档导航图全量检查（多级 index/目录树）与验证证据类规则仍属 #13 后续。
- macOS/Windows、正式发布、rc.6 官方归档消费仍 UNVERIFIED。
