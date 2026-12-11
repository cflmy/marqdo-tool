# 协议基线

`marqdo-lint` 只读取 Marqdo 可执行文件通过公开协议写出的数据；不链接核心
Rust crate，也不读取核心私有文件。

## 当前冻结核心

| 项目 | 固定值 |
|---|---|
| 产品版本 | `3.1.1-beta.2` |
| 公共源码提交 | `97fc603da8cb0fa4bd62a161ba7e869331c89102` |
| Linux x86_64 归档 SHA-256 | `8d1f903441c19857b295e9ee0b6e20df777d8d549ef2183e2af6054bcccb4567` |
| 归档内 CLI SHA-256 | `d69e37c95a24bb38a0264746697d930581e15e4e8db7ecee7804348bd17fb674` |
| 归档内 Worker SHA-256 | `f35161f99e205fedb2a645d50dada3bcca926d0697c6a6d7cf26096a4b2d1974` |
| Markdown Profile | `marqdo.md.v1` |
| Analysis | `marqdo.analysis`（无协议版本号） |
| 外部工具 | `marqdo.cli-tool`（无协议版本号，`requires.protocols`） |
| Lint 输出 | `marqdo.lint`（本工具自有格式身份，version 1） |

版本门槛是 SemVer 预发布范围 `>=3.1.1-beta.2,<4.0.0`。Analysis 的身份是
稳定字符串 `marqdo.analysis`，没有 `schema_version`、`api_revision` 或
`generation` 成员。旧制品（包括 `schema_version: 3` 的 rc.4/rc.6 制品）由当前
校验器明确拒绝并提示用当前 CLI 重新生成；没有探测、双读、fallback 或旧
解码器。

## 实际消费的命名能力

Tool manifest 只声明本工具真实消费的能力：

```json
"requires": {
  "protocols": {
    "marqdo.analysis": {
      "features": [
        "marqdo.analysis.call_bindings",
        "marqdo.analysis.document_ast",
        "marqdo.analysis.function_signature"
      ]
    }
  }
}
```

- `document_ast`：`modules[].document` 是 canonical Markdown AST 投影。
- `call_bindings`：调用规则读取 `calls[].state/target_kind/target_owner/reason`。
- `function_signature`：标题、模式、section range 与函数归属来自
  `units`/`functions[].signature`。
- Lint 不消费 Observation，因此不声明 `marqdo.observation`；也不声明
  `marqdo.cli-tool` 为自身依赖。

能力报告由 `marqdo inspect --environment --json` 离线给出，消费者只要求实际
需要的能力，不猜测产品版本。缺少必需能力时 CLI 在安装/启动前拒绝并给出真实
身份。

## 唯一静态边界

- 普通检查只执行一次 `check ENTRY --json --emit PATH`。`modules[].document`
  是 canonical Markdown AST 投影，`modules[].source` 是唯一可信源码。
- `inspect` 不再进入 Lint 的机器路径。需要人工调试时由用户直接运行核心。
- `--refs` 只在用户显式要求核验未导入本地目标时使用。它会改变诊断与
  Analysis 字节，不能作为 run/call 的 Observation 绑定。
- 每个 span 都是对应 `modules[].source` 中的半开 UTF-8 字节偏移。读取
  document、units、references、calls、resources 之前先校验
  `sha256(source) == source_digest`。
- Tool manifest 只声明 `requires.protocols`；核心只注入 `MARQDO_BIN`，不再
  注入 `MARQDO_API_REVISION`。

## 扩展与失败状态

- Analysis 根与 `diagnostics[].extensions` 的扩展 wrapper、能力身份、重复键、
  预算与关键性按 CLI `spec/protocol-evolution.md` 校验。
- 未知非关键能力在 wrapper、身份与预算校验后跳过，不改变核心结果；未知关键
  能力拒绝该 Analysis 并报告能力身份。
- 重复对象键在任何深度都拒绝，绝不“最后一个值生效”。`extensions` 的数据
  深度与编码字节数受预算限制。
- `complete`：公开 Analysis 与 artifact source 已通过协议校验。
- `analysis_incomplete`：`check` 失败或 alignment 不唯一。Lint 返回退出码
  `2`，不得输出“检查完成”。
- 旧制品、版本成员、无效模块身份、摘要不符、越界或非 UTF-8 边界的 span 都是
  协议错误，返回退出码 `2`，并提示重新生成 Analysis、重装 Tool、重建 lint。

## 历史基线（已被取代）

rc.4/rc.6 的 Analysis revision 3、CLI Tool revision 1 与
`requires: {api_revision, analysis}` 基线已由 ADR-0077 的无版本合同取代
（`marqdo-cli` 3.1.1-beta.2）。旧验收记录保留在
[VALIDATION.md](VALIDATION.md) 的历史小节，不参与当前门禁，也不并列维护第二
套现行结论。
