# 命令参考

```bash
marqdo-lint index.mq.md
marqdo-lint . --profile recommended --format json
marqdo-lint index.mq.md --refs
marqdo-lint index.mq.md --fix safe --dry-run
marqdo-lint index.mq.md --fix safe
marqdo-lint explain MQD-BRANCH-001
marqdo-lint rules
```

`rules` 和 `explain RULE_ID` 不要求核心。`--format json` 对两个命令同样有效。

## 核心选择与版本

直接运行时通过 `MARQDO_BIN` 或 PATH 查找核心。Tool 分发时核心由父进程
通过 `MARQDO_BIN` 注入，并设置 `MARQDO_API_REVISION=1`。核心版本必须是
`>=3.0.0-rc.4,<4.0.0`；更早的预发布版本会以退出码 `2` 拒绝。

## `--refs`

默认 Analysis 只验证已经加载的模块。普通本地链接的状态是 `not_loaded`，
表示未核验，不是断链。只有用户显式传入 `--refs` 时，Lint 才让核心扩展
链接目录并核验未导入的本地目标。`--refs` 会改变诊断和 artifact 字节，
因此不能用于 run/call 的 Observation 绑定。

## 配置

```toml
schema_version = 1
profile = "recommended"
min_narrative_ratio = 0.50
short_function_max_statements = 4

[rules]
"MQD-STYLE-001" = "off"

[[suppress]]
path = "index.mq.md"
rule = "MQD-PARAM-001"
function = "计算折扣"
reason = "参数约束在同目录的商品契约中集中维护"

[fix]
mode = "safe-only"
require_semantic_equivalence = true
```

`strict-doc` 将解释覆盖类提示提高到 warning，`minimal` 保留核心布局检查，
`migration` 淡化叙述比例并暂停部分排版提示。`--profile` 优先于配置的
profile，单条规则覆盖在 profile 之后应用。抑制项按报告路径、规则和可选的
函数名及精确字节区间匹配。安全拒绝诊断不会被关闭。

## 报告

[JSON Schema](../schemas/marqdo-lint-v1.schema.json) 定义单文件报告和多文件
报告。多文件报告将单文件报告按路径排序，并附汇总。源码路径优先相对于调用
目录，目录之外的文件使用 artifact 中的项目相对路径。诊断按起始偏移、结束
偏移和 Rule ID 排序。所有 span 均为对应 artifact source 中的半开 UTF-8
字节区间，摘要是原始字节的 SHA-256。

只有报告恰有一个函数时，顶层 `metrics.narrative_ratio` 才使用该函数的比例。
缺少分母、缺少分析或报告含多个函数时该值为 `null`。人类输出使用从 1 开始
的行号和 Unicode 代码点列号。

## 退出码

- `0`：检查完成且低于 `--fail-on` 门槛。
- `1`：达到门槛，或安全修复被拒绝。
- `2`：分析不可用、旧制品/协议错误、配置错误或工具错误。

`analysis_incomplete` 永远返回 `2`，即使 `--fail-on never`。

## 安全空白修复

`--fix safe --dry-run` 验证并将 unified diff 写到 stderr。去掉 `--dry-run`
后保留权限并逐文件原子替换。当前只清理纯空格/制表符行和补文件末尾换行。
如果这些字节属于代码围栏、前置元数据或其他保留原文的节点，验证会拒绝写回。
候选在临时目录中保留项目相对路径，用同一个核心重新执行一次 `check --emit`；
比较规范化 document、执行载荷顺序和 Analysis 指纹。列表、标题、载体和模式
的调整由作者按诊断手动完成。
