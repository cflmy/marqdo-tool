# 验收记录

当前门禁只接受 Marqdo `3.1.1-beta.2` 的当前无版本 `marqdo.analysis` 合同
（见 [PROTOCOL_BASELINE.md](PROTOCOL_BASELINE.md)）。验收由真实 CLI、本仓
测试与打包安装入口执行；未运行的项写 `UNVERIFIED`，不以历史结果代替。

## 冻结核心

| 项目 | 固定值 |
|---|---|
| 公共源码提交 | `97fc603da8cb0fa4bd62a161ba7e869331c89102` |
| Linux x86_64 归档 SHA-256 | `8d1f903441c19857b295e9ee0b6e20df777d8d549ef2183e2af6054bcccb4567` |
| 归档内 CLI SHA-256 | `d69e37c95a24bb38a0264746697d930581e15e4e8db7ecee7804348bd17fb674` |
| 归档内 Worker SHA-256 | `f35161f99e205fedb2a645d50dada3bcca926d0697c6a6d7cf26096a4b2d1974` |

核心二进制在门禁前后必须保持同一 SHA-256，证明 Lint 没有修改核心。

## 当前门禁

| 门禁 | 内容 | 判定 |
|---|---|---|
| G01 | `scripts/check-no-legacy.sh` | `src/`、`tool.json`、`scripts/` 无旧契约读取路径 |
| G02 | `cargo fmt --all -- --check`、`cargo clippy --all-targets --locked -- -D warnings`、`cargo test --locked` | 全部退出 0，记录通过数 |
| G03 | `scripts/package-tool.sh` + 隔离注册目录 + `marqdo tool install/list/remove` | 安装、分发、卸载成功，退出码透传 |
| G04 | 正向规则与安全修复 | inventory、多臂、嵌套循环、Knowledge 示例均为 `complete`；dry-run 不写；正式修复幂等 |
| G05 | JSON 报告契约 | 单文件报告通过 `schemas/marqdo-lint-v1.schema.json` 校验 |
| G06 | 负例 fail closed | 携带 `schema_version` 的旧制品、旧字段集合、错误 `source_digest`、旧 Tool manifest、未知关键能力、重复键、超预算、非法 wrapper 均失败 |
| G07 | 单核心证据 | manifest 绑定核心源码/归档/二进制 SHA |
| G08 | 文档事实一致 | README、PROTOCOL_BASELINE、VALIDATION、CLI 只描述当前边界 |

G02/G03 由 `scripts/package-tool.sh` 与 CI 治理计划执行；G06 的协议负例由
`tests/input_pipeline.rs`、`tests/protocol_extensions.rs` 与
`tests/cli.rs` 覆盖，并另有真实 CLI 的 `tool install` 负例。

## 负例

- 携带 `schema_version`（任何值）的 Analysis → 退出 2，提示用当前 CLI 重新
  生成，不探测、不双读；
- 旧字段集合（缺少 `source`/`document`/`anchors`）→ 退出 2，提示重新生成；
- `sha256(source)` 与 `source_digest` 不符 → 退出 2，不运行规则；
- 旧 `tool.json`（`schema_version`、`api_revision`、`analysis`）→
  `tool.manifest_retired_version`，安装失败；
- 声明 CLI 未提供的能力 → 安装前拒绝并报告能力身份；
- 未知关键扩展 → 拒绝该 Analysis；未知非关键扩展 → 跳过且核心结果不变；
- 重复对象键（含能力身份）、非法 wrapper、超预算 data → 退出 2。

单元/集成测试还覆盖非法模块身份、重复 unit/function、越界或非 UTF-8 边界
span、坏 statement/expression 形状、坏 reference state、resource
`content_digest` 与 AST literal 不符等 fail-closed 路径。

## 复现

```sh
export MARQDO_BIN=/abs/unpacked/marqdo-3.1.1-beta.2-x86_64-unknown-linux-gnu/marqdo
sha256sum "$MARQDO_BIN"                  # d69e37c9…
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
./scripts/check-no-legacy.sh
./scripts/package-tool.sh
export MARQDO_TOOL_HOME="$PWD/target/validation/registry"
"$MARQDO_BIN" tool install .cache/tool-bundle/tool.json
"$MARQDO_BIN" lint examples/nested/inventory.mq.md --format json
"$MARQDO_BIN" tool remove lint
sha256sum "$MARQDO_BIN"                  # 前后一致
```

`tests/fixtures/current/` 的 Analysis 由上述固定 CLI 真实生成；
`tests/fixtures/rc4/` 只作为旧制品的拒绝负例保留，不参与正向规则。

## 已知未验证项（诚实记录）

- `UNVERIFIED`：本仓库无法取得 qdagent/qdqc 的固定提交归档，未完成独立应用
  试跑，不声明误报率。
- 旧 rc.4 时代的 `scripts/validate-control-flow.py` 固定 rc.4 常量与代理核心，
  仅作为历史审计记录保留，不再作为当前门禁运行。当前门禁见上表。

## 历史

旧核心与旧制品验收记录保留为 `docs/validation/historical-*.json` 与 rc.4
fixture，仅用于审计追溯，不参与当前门禁；当前树没有对旧核心或旧字段集合的
兼容路径。
