# Marqdo-knowledge 开发规范

> **状态：拟实施的单一目标架构（首个稳定版之前，允许破坏性重构）**  
> 审计基线：`cflmy/marqdo-cli@e6066e6ba91981b7d2bc55191b7eb54387ee34d3`（master）  
> 编制日期：2026-11-25  
> 适用对象：新仓库开发者、架构审查者、测试与发布负责人  
> 规范术语：**必须**为验收要求，**应**为默认设计，**可**为非必需扩展。除明确标记为上游现状的内容外，本文描述的是目标设计，而不是已经实现的功能。

## 0. 开发者导读与不可变目标

Marqdo 是以 Markdown AST 为基础的编程语言。文档可以同时承载自然语言知识、公式、表格、代码资源以及具有确定执行语义的函数。Marqdo-knowledge 是独立的 CLI Tool，作用是把已有文档的结构、链接与程序语义编译成可寻址、可检索、可遍历、可切片的知识库。它不执行知识，不创建新事实，不负责形式化证明，不负责智能体决策。

**代码即文档，文档即知识库，知识即可执行。** 这里的知识库指原始 Markdown 文档及其明确引用的资源，而不是另写一份数据库描述语言。SQLite 是可删除、可重建的派生制品；知识图是原始结构与引用及计算关系的投影；OKF（Open Knowledge Format）是开放 Markdown 组织约定，而非新的必需输入语言。

最终使用体验如下（目标命令）：

```sh
marqdo tool install ./dist/tool.json
cd my-knowledge
marqdo knowledge compile .
marqdo knowledge query '如何判断量子态是否合法' --kind function
marqdo knowledge query '概率归一话' --format markdown
marqdo knowledge check .
```

已有 `.md` / `.mq.md` 目录不需要初始化、转换或生成元数据即可编译。正常使用仅增加 `.marqdo/knowledge.sqlite` 一个持久化派生制品（SQLite 临时事务文件不属于知识格式）；用户不需要维护 `knowledge.yaml`、节点清单、关系声明、JSONL 图谱、向量文件或独立知识 IR 文件。任何数据库状态不得成为独立知识真相。

首版必须同时交付静态知识编译、精确寻址、全文与模糊搜索、关系查询、知识切片、增量更新、OKF 元数据识别以及可选语义检索的真实接入。不是把六项任务做成六个服务。只发布一套当前架构；历史协议、试验数据结构和已废弃代码可在 Git 中追溯，不能继续成为运行路径。

## 1. 上游审计及接口决策

### 1.1 审计证据与可信边界

本规范基于 GitHub 默认分支 `master` 的上述固定 SHA，而不是旧版 `cflmy/marqdo` 或之前的 beta 架构。`docs/STATUS.md` 在该树记录已发布 RC.3，发布源提交 `1e2a045cc78bf40972181abb44e7117c56cf4401`，Linux x86_64（glibc 2.39）。状态文件记载候选树 607 个测试通过、2 个忽略等历史执行证据；这些不能替代对本审计 SHA 或未来 Knowledge SHA 的重新测试。本文作者只进行了源码/规范静态审计，未在本次工作运行上游测试或验证二进制。

上游权威顺序：现行 `spec/` 与 schemas、实现、同 SHA 测试证据；若三者冲突，报告阻塞并修正上游，不以过往 ADR 中的旧例子替代真实行为。参考 [CURRENT](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/docs/architecture/CURRENT.md)、[STATUS](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/docs/STATUS.md)、[ADR-0068](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/docs/adr/0068-single-current-public-contracts.md)。

### 1.2 当前协议矩阵

| 边界 | 当前真实契约 | Knowledge 决策 |
|---|---|---|
| Markdown | `marqdo.md.v1`；Comrak `=1.0.0`，固定选项 | 复用上游文档事实，不复制 Marqdo 语言 parser |
| 语言映射 | `@exec` / `@knowledge`，载荷内关键字控制流 | 只消费 Analysis 的执行语义 |
| 静态分析 | `marqdo.analysis`, `schema_version: 3`（所有项目固定） | 唯一计算语义输入；验证 schema、字段及来源 |
| 运行观测 | `marqdo.observation`, revision 1 | 本项目不消费、不生成；不要求 observation |
| CLI Tool | `marqdo.cli-tool`, revision 1，`requires.api_revision: 1` | 安装独立可执行程序，声明精确 analysis: 3 |
| Plugin / Provider / Foreign | 各自独立授权与契约 | 非本工具运行路径；不得绕开运行时或复用其权限 |
| 包与扩展选择 | 当前 lock v4 | 由 CLI 负责解析，Knowledge 不实现包解析器 |
| Heading Annotations | 提案，未实现 | 不依赖，不引入 `@fact` 等替代关键字 |

旧 Trace、Analysis v2/v3 内容选择、版本数组和交集协商已退出当前架构。禁止 `--legacy`、历史数据库 reader、协议试探式调用、旧字段回退、旧新双 writer。正常协议变更必须同时修改生产者、规范、schema、真实消费者、夹具和 CI；删除被替代的活跃路径。SQLite schema 不兼容时给出显式重建指令，不自动迁移。产品版本和 schema 修订号是不同概念，不为数字整齐而递增协议编号。

上游参考：[analysis.md](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/spec/analysis.md)、[cli-tool.md](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/spec/cli-tool.md)、[observation.md](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/spec/observation.md)、[协议收敛策略](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/docs/architecture/PROTOCOL_CONVERGENCE_POLICY.md)。

### 1.3 实际源码发现与上游前置门禁

| ID | 审计发现 | 必须处理的目标 |
|---|---|---|
| U01 | `analysis.rs::build` 遍历 `LoadedProject.files`；入口闭包不同于整个知识库 | Knowledge 发现全部根内文档，CLI 提供可批量分析已指定源集合的通用静态入口；保持原单入口 check 行为 |
| U02 | `units_json` 只有 id/kind/name/level/span/function；没有 effective mode、heading span、父身份、anchor map | 在现行 Analysis 中增加结构化文档字段；不能从 title 字符串猜测模式或拆分 ID 推断层级 |
| U03 | `inspect --ast --json` 现有输出已在 Markdown profile 中描述，但实现直接序列化 entry AST；没有与多模块 Analysis 同一事务和 digest 的完整文档投影 | 把规范化文档节点放入唯一现行 Analysis，由同一解析结果产生；inspect 复用共同投影逻辑，不作为 Knowledge 长期机器接口 |
| U04 | `resolve_reference` 只在已加载模块中按路径找目标；对未加载文档/普通资源 unresolved；同名 fallback 使用 `.find` | 公共输出应区分外链、范围外、缺失、歧义、仅不在 loaded set；对 Marqdo 目标由上游给出无歧义 anchor map/解析结果，不允许 Knowledge 模糊补绑 |
| U05 | `relative_path` 是 package-relative，Analysis 无完整物理路径映射；依赖/stdlib 同名路径不能拼根路径读取 | 根内源码以已验证映射读取；依赖源码需显式导出可校验字节或用户指定受控映射，否则只保留外部符号描述 |
| U06 | `analysis.schema.json` 对 units/imports/references/calls 等多处仅验证 array，无法保证内部完整性；span 端点不能仅靠 JSON schema 校验 | 消费者严格语义校验；推动上游 schema 补全结构；负例用真实 CLI 输出及独立篡改夹具 |
| U07 | `calls_json` 根据唯一 CallBindingTable 输出 state/target；动态目标为 unresolved，插件仅 export 名；effects 为 unknown | 保留 unresolved 及 unknown，不能按相似名称绑定、不能把插件名称推断为唯一跨包身份、不能推断纯函数 |
| U08 | Markdown profile 支持表格、数学、任务列表及 front matter，但禁用 footnotes；OKF 普通 Markdown 可含脚注 | 普通 `.md` 用 CommonMark/GFM + footnotes 文档解析；`.mq.md` 必须维持上游 profile，不能启用新语法或把脚注当作既有 Marqdo 语义 |

U01–U06 是集成工作，不允许因这些问题把核心语言实现复制到 Knowledge。上游目标设计（**待实现、待联调**）：在 `marqdo check --emit PATH` 的同一 Analysis 边界中提供明确的批量/文档扫描能力，例如 `marqdo check --documents ROOT --emit PATH`（参数拼写可在上游 ADR 确定，最终只保留一种）。它只分析显式范围、共享准备阶段和绑定逻辑；普通文档不会进入可执行函数注册。批量中每个独立入口需按真实项目和依赖上下文准备，不把多个工程任意合并成一个 Program。公共输出至少有：选定源的模块及文档身份、结构化 AST 节点/父索引、有效 mode、heading span、anchor map（含歧义信息）、来源摘要、完整性及诊断、引用的原始 URL 与绑定状态。对于有多个编译上下文的根，保留各入口的归属；不得因合并产生错误绑定。若当前 Analysis 对象不能表达这些事实，应在稳定前原地替换该规范，更新生产者、所有消费者和校验，不发明额外 Knowledge-only sidecar；用精确契约和上游 fixture 作为联调目标。

开发阶段可以先用现有 `check ENTRY --emit` 对合法入口及闭包做适配，普通 Markdown 可独立解析；这是阶段实现，不是最终永久双路径。U01–U06 的必要接口闭合并经真实 CLI 测试之前，不得宣称完整验收。无需把所有优化都放进上游；如果明确规范化的单入口 Analysis 已足够支撑某个能力，可在 Knowledge 端对多入口结果去重，前提是同一准备上下文、身份、源摘要和绑定一致。最终选择记录于上游 ADR 并删除过渡路径。

关键审计位置：[analysis.rs](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/crates/cli/src/analysis.rs)（23–70、189 起、373–483、484–607）、[check.rs](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/crates/cli/src/commands/check.rs)、[inspect.rs](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/crates/cli/src/commands/inspect.rs)、[loader.rs](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/crates/cli/src/loader.rs)、[analysis.schema.json](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/spec/schemas/analysis.schema.json)、[markdown-profile.md](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/spec/markdown-profile.md)。

### 1.4 安装与进程契约

构建产物示例（Unix；Windows 使用实际 `.exe` entrypoint）：

```json
{
  "schema": "marqdo.cli-tool",
  "schema_version": 1,
  "name": "marqdo-knowledge",
  "version": "0.1.0",
  "command": "knowledge",
  "entrypoint": "bin/marqdo-knowledge",
  "requires": {"api_revision": 1, "analysis": 3}
}
```

`tool.json` 是上游规定的工具发布清单，不是用户知识库的配置文件。按当前契约安装：`marqdo tool install PATH`、`marqdo tool list`、`marqdo tool remove knowledge`。工具启动读取 `MARQDO_BIN` 与 `MARQDO_API_REVISION`；后者不匹配或缺失时提示通过 Marqdo 启动（开发测试可显式传入固定 CLI 路径，不添加 PATH 自动探测或旧变量）。以 argv 直接调用 CLI，不拼 shell 字符串。只调用当前规范的静态命令，`--help` 不启动核心。对 Analysis schema 3 之外输入拒绝，不做多版本解析。每次调用使用独占临时目录/输出路径、检查退出码、校验新鲜制品及输入快照，超时终止子进程，清除临时数据。

Tool 运行于当前用户 OS 权限，不受 `.mq.md` 沙箱自动约束。不得声明不存在的沙箱保护。Knowledge 无运行、插件 dlopen、foreign 启动、自动联网安装、自动读取秘密等路径；唯一允许的远程网络为用户明确开启的语义检索 provider，见 §8。

## 2. 范围与设计约束

### 2.1 功能范围

- 输入：普通 `.md`、Marqdo `.mq.md`、符合 OKF 约定的 Markdown，以及显式引用的本地资源；不要求所有知识文档含 front matter。
- 编译：发现、结构提取、身份绑定、关系链接、索引、诊断、增量事务更新。
- 查询：精确地址、自然语言/关键词、模糊词形、语义增强、图谱邻域、正反向依赖、原生 Markdown 切片。
- 输出：默认一个可重建 SQLite 库；终端默认原文/简洁人类结果，机器 JSON；按需导出 Markdown 通过标准输出或用户重定向。不得自动生成 OKF bundle 或复制源码树。
- 开放互操作：读 OKF 原生文件及元信息，源文档不被修改；保持 Git 可编辑、可比较。普通文档不是 OKF concept 也应能被索引。

### 2.2 明确非目标

不做 `marqdo-prove`（证明、义务、证书、Lean、证据验证）、运行时、智能体框架、自动学习、自动事实提取/关系推断、自动代码重写、知识服务器、Web UI、独立向量库/图数据库、分布式知识链接、RDF/OWL、本体编辑器、专用查询语言、历史迁移器。OKF 已有 provenance/verified 字段可作为普通元数据读取，不验证真实性、不执行 attester、不衍生证明或信任评级。Observation 不纳入依赖。

不创建额外的可编辑 schema、关系表、标签清单。作者需要建立关系时使用原生 Markdown 链接；程序依赖由现行 Analysis 提供。若将来业务需要语义关系，先以真实用例论证，不预设几十种边类型。

## 3. 用户知识源码与 Markdown 语义

### 3.1 最小示例

以下为目标 fixture；必须由测试中真实 CLI 检查，不能用本规范示例代替已执行证据。标题 anchor 的实际拼写以 CLI 输出为准；示例采用语义名称链接，需在 U04 联调中验证唯一性。

```markdown
---
type: Theory
title: 经典力学
tags: [physics, mechanics]
---

# 经典力学

## @knowledge 牛顿第二定律

合外力等于质量与加速度的乘积。

$$
F = ma
$$

| 符号 | 含义 |
| --- | --- |
| m | 质量 |
| a | 加速度 |

计算入口：[计算力](#计算力)。

## @exec 计算力

`params(m, a)`

依据[牛顿第二定律](#牛顿第二定律)。

`return m * a`
```

元信息完全可省略。图中有文档、命名空间、知识章节、函数、公式、表格、语句节点，以及包含、引用关系；`计算力` 的参数与可调用身份必须来自 Analysis。普通链接只能表达引用，不代表实现正确、因果关系或知识蕴含。函数调用才能形成 `calls`。工具查询返回代码位置和接口，不执行函数。

### 3.2 源码语义与粒度

| 原有元素 | 知识投影 |
|---|---|
| 文档根、H1–H6 | 文档/标题节点，逻辑父子关系来自标题栈/上游 units；不等同于 Markdown DOM 树 |
| 普通段落、列表、引述、表格 | 保留 AST 与原文，作为知识内容和搜索片段 |
| 公式、代码围栏、图片、资产 | 可读资源，绝不自动执行；运行时 Formula/Code 只由 Analysis 认定 |
| `[]()`、图片 URL、脚注引用（支持的普通 Markdown） | 引用及来源；不调用、不导入、不授予权限 |
| Exec H2 | `FunctionId`、签名、语义与所属 UnitId；H3–H6 不产生函数 |
| Exec 模式内的 Strong/Emph/inline Code | 载荷由 CLI 解析；不能按样式自行决定操作 |
| 语句、表达式 | Analysis 节点、字节跨度；可作精细定位和索引，默认不单独返回给 LLM |
| front matter `import` | 仅 Marqdo 的显式模块导入，其他字段保留为数据 |

根默认 Knowledge、标题模式沿最近祖先继承，Setext 和 ATX 行为按当前 mapping；普通 `.md` 中 `@exec` 字样永不产生可执行对象。代码围栏中的标题、链接和伪代码不是文档真实结构；表格中的载荷不执行。不能根据执行语句是否解析成功将其偷偷降级为正文。非法 `.mq.md` 必须有明确诊断，不得给出有效可执行入口。

对于普通 `.md` 使用固定 CommonMark/GFM/footnotes 选项，保留原始 UTF-8 bytes；对于 `.mq.md` 采用上游 Markdown profile 和公共文档投影，绝不以普通 Markdown parser 的结果重判执行语义。普通 Markdown 的 parser 只负责叙述结构，两个 profile 不代表两代语言或两套知识模型。不要对 Markdown 结构用正则自行分析。

## 4. OKF：兼容原生组织，而不是增加格式

参考 [OKF v0.3 官方规范](https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md)（查询日 2026-11-25）及 [发布说明](https://cloud.google.com/blog/products/data-analytics/introducing-okf-v0-3)。实现前应将采用的规范 commit/digest 写入仓库测试说明（不是用户知识文件）。本项目只采用当前 0.3 语义，不为旧 OKF 版本实现独立 reader。

- 已有合法 YAML `type` 文档可被识别为 concept；其相对路径身份与 Knowledge 文档 ID 建立映射，而不是重复创建文件级节点。
- 识别 `title`、`description`、`tags`、`resource`，保留其他已有字段，包括来源、生成者、生命周期、计算描述以及未知扩展键；不要求用户补写。元数据声明不改变程序语义。
- `index.md` / `log.md` 按 OKF 识别导航/历史角色，不当成 concept，但 Native 知识查询可索引其内容并标注角色。无 `type` 文档不是 OKF concept，仍为 Native 知识；隐藏文件及目录不是 OKF bundle 内容。
- OKF 的 bundle-root 绝对式链接 `/foo.md` 是知识根内逻辑路径，非 OS 根路径。只有明确 `--okf` 检查范围/识别到明确 bundle 时才赋予 OKF 语义；Native 中此类路径不得读取 OS 绝对路径。相对链接从引用文档目录解析；OKF 路径字段仅提取规范定义的可寻址值，普通字符串不当路径。
- 支持普通 OKF Markdown 的脚注，`.mq.md` 沿用 CLI profile；不假装 profile 不同仍可无损通过所有 OKF 语法检查。遇到无法表达的组合给出可定位的诊断。
- 普通 Native 模式允许非 OKF 文档。`check --okf` 只验证明确提供的 bundle 按 OKF 结构、字段及链接约定；应遵循规范对 unknown keys/types、可选字段和非 concept 文件的宽容规则，不能自行收紧为强制字段。目标是兼容消费和针对已支持条款的检查，不宣称通用 OKF attestation 验证器。
- `Attested Computation` 的输入元数据仅保存与索引；不执行 executor 或 attester，不从 Marqdo 函数自动生成此类型。

OKF 适配只是一套在文档层的识别与校验，不是新项目类型。禁止生成 `okf.yaml`、`knowledge.yaml`、逐函数 concept 副本或同步两棵目录。未知 YAML 要保留原文；解析需限制输入大小、深度和别名展开。无效 Marqdo front matter 依 CLI 错误处理；普通 Markdown 的可选元数据无法解析时保留原文并诊断（OKF 检查按规范判定）。

## 5. 编译模型：一棵文档树与一张关系图

```mermaid
flowchart TD
    S[原始 Markdown / Marqdo 文档与显式资源] --> D[发现与源快照]
    D --> A[文档 AST / 唯一 Analysis]
    A --> G[知识节点与有向边]
    G --> Q[SQLite 事务 + 全文/模糊/可选向量索引]
    Q --> R[统一 query]
    R --> M[原生 Markdown / 结构化 JSON]
```

图的逻辑定义 `G=(V, E_contains ∪ E_references ∪ E_imports ∪ E_calls)`。资源节点属于 V；图可以有环，但 contains 必须无环且单父。普通文本的相似性只属于搜索分数，不是持久化事实边。四种关系已足够支撑首版，不定义 `supports`、`contradicts` 等无法自动确定的知识语义。

### 5.1 节点与来源

建议单一 `Node` + `NodeKind` 枚举，不为每个 AST 节点引入一套独立 class/数据库。最小节点类型：`document`, `namespace`, `section`, `function`, `statement`, `resource`, `external`；需要细粒度表达式时作为语句结构子位置而非独立搜索条目。标题单元与其函数采用同一图节点（保留两种原生 ID 的映射），避免双节点/双文档。普通 AST 子节点可以存内部结构与位置，不要求每个 inline text 都建图节点。段落/列表/表格片段用于检索时指向归属节点。外部节点/未解析目标区分，不能把不存在的目标伪装成有效函数。

每个节点保存：结构化身份键、kind、所属文档与父节点、标题、原始来源范围、内容摘要、可选 program metadata、检索内容；每条边保存：源节点、目标或未解析对象、kind、origin（document 或 analysis）、原始引用值、源文件 span、解析状态和编译上下文。重复链接的多个出现位置必须保留。运行时资源与文档资源应区分 metadata 类型，不以同名猜测等价。

### 5.2 三个不同的身份

1. **逻辑身份**：根/文档路径 + 上游 UnitId 或 FunctionId。数据库内部用结构化 tuple 编码（例如 canonical JSON array 后 UTF-8 percent encoding，严禁直接拼接未转义的 `#`, `::`, `/`）；对外返回可复制的 opaque canonical ID。函数节点以 UnitId 为统一节点键、FunctionId 为精确唯一别名。
2. **源位置**：source_digest + 原始 UTF-8 半开字节范围；人类行列仅为展示。不能用 Unicode 字符序号替代 bytes；CRLF/BOM/CJK/emoji 必须精确。对 `span` 验证起止、UTF-8 边界、owner，源摘要不匹配拒绝切片。
3. **快照身份**：规范化输入清单、原始字节哈希、相关 Analysis、锁与 stdlib 摘要以及编译器/索引配置的逻辑摘要；不含机器绝对路径、时钟、SQLite 页顺序。

有 manifest 时尊重上游 root_id 与 package_instance_id；多入口同一个模块只在相同绑定/摘要/语境下合并。无 manifest 时 upstream `workspace_snapshot` 随内容及入口加载范围改变，不能作为长期文档 ID；Knowledge 在选定根内使用根相对路径作为本地逻辑地址，另存真实 Analysis root_id 与其 digest 作执行上下文，不能伪造稳定全局身份。跨数据库身份比较不在首版范围。文件/标题改名是地址变更，旧地址返回不存在/过期而不是自动相似映射。

语句及资源的 ordinal/结构路径仅在绑定源快照内有效；内部 ID 包含文档/所属函数、节点类型、AST 结构路径及源摘要，不声称在编辑后永久稳定。内容摘要不是逻辑身份：两个相同公式可位于不同章节。

### 5.3 引用及调用解析

| kind | 来源 | 遍历规则 |
|---|---|---|
| contains | AST / units 及 Analysis body | 知识范围、上下文父节点 |
| references | Markdown link/image、已识别的 OKF 路径字段 | 指向文档/章节/资源；不意味着执行或必要计算依赖 |
| imports | Analysis imports.resolved | 指向真正已绑定模块或明确未解析目标 |
| calls | Analysis calls.state/target | `function` 精确链接到 FunctionId；builtin/plugin 保留外部描述；dynamic/unresolved 不猜测 |

每个引用相对源文件解析，处理 URL fragment 的合法 percent decoding（一次，禁止 NUL/路径越界），外部 URL 仅作为文本/外部节点保存，绝不请求。仅在选定根范围内安全解析普通文档及已发现文件；`.mq.md` anchor 必须用上游精确映射。没有 fragment 时目标为文档节点。目标存在但不在此次执行闭包不是断链；区分 missing/ambiguous/out_of_scope/external/dynamic/unresolved。对于上游已经 resolved 的 Marqdo link 不重写；若上游和知识索引映射冲突，报接口错误（U04），不偷偷重绑。普通 Markdown 重复标题按固定 renderer 锚点规则处理，并保留原始 heading；无法唯一定位的名称不得猜测。所有边可查询原始位置与解析状态；未解析边不参与有效依赖闭包，但要随结果报告。

## 6. 编译范围、快照与错误策略

默认 `compile ROOT`：显式指定根（缺省当前目录），只发现其下 `.md`/`.mq.md`，排除 `.git`、`.marqdo`、隐藏目录、`target`、`node_modules` 等固定生成/依赖目录；不跟随符号链接（首版全部拒绝/跳过并报告，避免环和逃逸）。额外排除可由重复 `--exclude GLOB` 指定并记录数据库 build metadata；不添加配置文件。对真实链接的非 Markdown 资产只记录路径、类型、摘要/大小（受预算）；不读取任意二进制建立全文索引，不做 OCR。禁止扫描父目录、HOME、缓存或网络。若传入单个文件则根为明确参数或所在目录，编译范围必须可重复且可见；不自动把上游包路径当作扫描根。

文件发现按规范化相对路径排序；路径归一化不得导致 NFC 或大小写碰撞被静默合并。每个根有独立 sqlite；外部依赖、stdlib 可用 Analysis 描述节点保留但默认排除全文候选。源码在受控根外且没有显式映射时，不展示源码、不伪造原文、不扩大读取权限。对嵌套 `marqdo.yaml` 不当成同一项目语境；按各真实入口解析或清晰标为独立边界。包解析与锁选择交给核心 CLI，不隐式 fetch/install/lock 或改写输入。

算法：

```text
resolve root & options -> enumerate inputs deterministically
  -> snapshot exact UTF-8 bytes + relevant source/lock/asset digests
  -> obtain current Analysis via explicit static invocation(s)
  -> verify protocol, semantics, source digests and provenance
  -> extract document structure and build unified graph
  -> resolve edges within scope; validate identities and references
  -> stage database update and all search indexes
  -> recheck inputs before commit; if changed, abort (no mixed snapshot)
  -> atomic transaction commit; emit summary and diagnostics
```

初次构建使用同目录临时库、提交后原子发布（不破坏已有库）；增量更新用 SQLite 事务，读者只见完整旧或新快照。启动检查数据库应用标识/schema revision/完整性。旧版本提示 `compile --rebuild`，必须由用户明确请求重建；不 silent migrate。编译失败不覆盖最后成功制品，查询不得将旧快照当作当前结果：默认 `query` 比对已记录输入清单和变化（包含新增/删除、锁、语义版本），不一致退出并提示 `compile`；仅显式 `--snapshot` 可读取上次构建并明显标注其摘要、stale 状态；不生成执行建议。

错误分级：非法 `.mq.md`、缺失 required schema、源摘要冲突、路径逃逸、身份歧义造成必需绑定错误、DB I/O/事务错误为阻塞；普通文档断链或不在范围内引用可以编译成带诊断快照（`check` 对确定的断链返回 1）。编译严格拒绝无效计算语义，不把失败模块伪装成 callable。诊断明确 code、严重级别、相对路径、span、修复建议。不能以吞错、跳过整个文档、不返回任何诊断获得绿色测试。

## 7. SQLite 后端：一个派生制品、一套数据模型

### 7.1 存储选择

采用 Rust + `rusqlite`（锁定实际版本，使用可重复构建的 SQLite bundled 配置，测试 FTS5 是否可用）。不依赖系统 sqlite CLI、SQLite 服务端或可加载扩展。禁止自动 `load_extension`。数据库文件是本工具私有派生格式；公共访问边界为 CLI 的查询接口，不将表结构承诺为稳定公共 API。不要求用户直接写 SQL。

推荐最小逻辑表如下。字段可根据实际 SQL 规范化调整，但一项事实只有一个权威记录；数据库表不是需要用户维护的知识格式。

| 表 | 关键字段 / 约束 |
|---|---|
| `build` | singleton、schema revision、compiler/CLI/profile identity、scope/options、snapshot_digest、logical_digest、build completeness、index algorithm/model identity |
| `documents` | id、相对 path（唯一，区分项目上下文）、原始 bytes、source_digest、format、OKF metadata、parse role、diagnostic status |
| `nodes` | id、canonical_key UNIQUE、kind、doc_id/parent_id、span_start/end、title、content_digest、semantic_digest、typed properties |
| `aliases` | canonical function/unit/OKF ID、context_id、node_id；只允许精确无歧义唯一绑定；不存搜索推断别名 |
| `edges` | source_id、target_id（nullable）、kind、origin、raw_target、state、source doc/span、context；保留每处出现位置 |
| `contexts` | actual Analysis root_id、entry identity、lock/stdlib/analysis digest、compiler identity、relevant source map；不得将两个不一致上下文合并 |
| `inputs` | root-relative source/manifest/lock/referenced asset 等、digest、size；构建输入清单 |
| `diagnostics` | code/severity/doc/span/message，及关联 build |
| `search_units` | rowid、node_id、片段范围、title/body/symbols/metadata/formula/table/link text 等；源结构生成，不能生成事实 |
| `search_fts` | FTS5，绑定 search_units；一次事务内插入、删除、更新 |
| `grams` | norm gram、search_unit_id、field；索引短中文和拼写候选；复合唯一键 |
| `embeddings` | 可选，search_unit_id、content/model digest、dimension、有限 float32 BLOB；失效即不可查询 |

SQL 设计约束：`PRAGMA foreign_keys=ON` 每连接设置；表使用明确类型和 CHECK；span 必须同时为 NULL 或有效；节点 doc_id 可对 external 为 NULL；未解析关系 target_id 必须为 NULL（保留 raw_target）；有目标的边必须引用真实 node。正反向边索引 `(source_id,kind)` / `(target_id,kind)`，文档/类型/父节点索引，grams 倒排索引。SQLite rowid 是物理身份，不对外返回。canonical key 和关系出现位置以结构化 tuple 去重，不能丢掉同一目标不同 span 的链接。所有 SQL 使用参数绑定，FTS 查询也应安全转义用户 token；限制 SQL 查询复杂度、禁止将用户输入直接拼成 SQL/FTS 操作符。

示意查询（参数化、不是完整 API）：

```sql
WITH RECURSIVE deps(id) AS (
  SELECT :seed_id
  UNION
  SELECT e.target_id FROM edges e JOIN deps d ON e.source_id=d.id
    WHERE e.kind='calls' AND e.state='resolved' AND e.target_id IS NOT NULL
)
SELECT n.canonical_key,n.kind,n.title FROM nodes n JOIN deps d ON n.id=d.id
WHERE n.id != :seed_id ORDER BY n.canonical_key;
```

`UNION` 以节点 ID 去重，防止环；带深度或路径时不能单靠 UNION 消环。实际 API 用可预算的 BFS/DFS 或受限 CTE，返回截断信息。不得默认扫描整个闭包。

### 7.2 数据库安全与更新

- `foreign_key_check`、`quick_check` / `integrity_check`（完整检查在 check 或发布测试）和索引一致性测试；不信任任意第三方 sqlite 的 schema、触发器或 extension。对已有库验证应用标识、格式、表与列；只按本工具创建的预期 schema 打开。限制数据库大小及查询资源。
- SQLite 连接读写分离，查询使用只读事务，`busy_timeout` 有界，写入竞争时失败并告知重试；不实现自制无锁数据库。默认使用常规 rollback journal 保持持久化产物单一；如以后性能测试证明需要 WAL，只允许其为 SQLite 内部临时事务文件，分发前 checkpoint；不得将未 checkpoint 的数据库主文件当完整快照。
- 初始化、全量重建、增量更新共享同一 schema 和提交验证路径，不复制编译管线。重建不删未知用户文件；如果目标是符号链接、非工具数据库，拒绝覆盖。并发重建与增量使用明确的互斥/发布机制，测试两个 writer、多个 reader、断电模拟及失败回滚。
- 数据库存储的原文与向量可能包含敏感知识，默认本地权限尽量限制为当前用户；不要将数据库、临时文件、用户路径和正文上传、提交或打印到日志。建议在项目的现有 ignore 机制中排除 `.marqdo/knowledge.sqlite`；工具不能擅自修改用户源码或 `.gitignore`。

## 8. 混合检索：第一版必需能力

精确地址仅适合已知对象；搜索必须在对象真实存在、但用户表达不一致时找到它。**召回允许近似，身份和绑定不允许近似。** 查询结果的候选评分不是知识真实性、程序正确性或执行许可的评分。禁止因为最高分就自动选择或执行函数。

### 8.1 索引粒度与字段

默认以 H2（知识/函数）及其他实际章节为主要结果单元；文档根承接标题之外的内容。按标题层次和 AST 块生成片段，超长块再沿段落/表格行/列表边界拆分，保留 UTF-8 源位置及所属节点。函数正文及其直接解释、相关签名、资源和内部语句的匹配都可提升函数节点排名；返回完整函数定位而非孤立语句。父章节与子章节不要把整个正文重复写入索引；命中多个片段按节点聚合，防止长文档用重复文本占据前 K 位。公式、GFM 表格、代码块、图片 alt、标题、路径、链接文字、OKF 标签/描述及实际 Analysis 签名都可检索；未声明的图片内容、隐含术语不生成。源文件自身已经包含自然语言解释，无需额外摘要。

搜索规范化与语言身份隔离：Unicode NFKC/大小写折叠/全半角/空白归一化仅用于索引和 query。保留原文及 canonical ID，不改变程序符号区分大小写、NFC 及其他规则。英文 camelCase、snake_case、kebab-case 可拆词；CJK 按 Unicode 字符处理（不要按 UTF-8 bytes 切 gram）。公式同时索引原始 LaTeX 以及保守词元，例如命令名，不做数学等价推导。

### 8.2 默认离线候选通道（全部必须实现）

| 通道 | 实现 | 作用 |
|---|---|---|
| Exact | canonical address 查表；精确名称/标题候选 | 已知地址直接命中；标题重名仍返回候选 |
| Lexical | SQLite FTS5 `unicode61`（含标识符拆分结果），BM25 字段权重 | 文本、标题、正文、标签、签名等词汇 |
| Fuzzy | 中文 bigram + 长词 trigram，短词 fallback，候选编辑距离 | 中文二字词、部分名称、漏字、错字、中英标识符 |
| Graph | 对高相关候选按受限关系扩展 | 理论到函数、函数到依赖、反向引用 |

SQLite FTS5 的 trigram tokenizer 不适合直接作为中文二字搜索唯一方案；参考 [SQLite FTS5](https://www.sqlite.org/fts5.html)。建议使用一张 grams 倒排表同时支持 2/3 gram，或 FTS5 trigram 加短词倒排（二者择一并以基准验证，不同时维护重复模糊索引）。一字查询仅做受限精确字符/前缀检索，并报告候选限制。长度 2–4 的查询允许受限单字符替换/增删，较长查询使用归一化编辑距离或 Damerau-Levenshtein；不要对整个知识库所有全文做 O(N*L²) 编辑距离。候选由倒排 overlap、精确片段、标题/标识符前缀联合召回，再在有限候选标题/词元上计算距离。短词没有共同 bigram 时，使用有限 unigram/短标题候选召回或受限索引，必须测试“量子归一话”等错字。

FTS5 BM25 数值方向为越小越相关，先转为排名；不同通道不直接加原始得分。默认安全词元化，用户输入引号、括号、`AND`、`*` 等不能导致 FTS 语法错误或 SQL 注入。对于无候选、空白、标点-only 输入给出明确结果；不把数据库全体作为兜底。

### 8.3 语义检索（功能必须交付，服务可选启用）

语义搜索用于同义改写及跨语言匹配，例如“消除向量模长影响”找到 `normalize`。它不能由字符串编辑距离保证；必须提供真实 embedding 接口与至少一个可重复验证的实际后端。默认 `compile` / `query` 离线，不要求模型或密钥；语义模式必须通过显式选项启用，不能隐式下载模型、上传内容、调用 LLM 或自动发现服务。

为避免再造基础设施，首版选择**一个**现行语义后端协议：OpenAI-compatible `POST /embeddings`（可接本机兼容服务或显式远程服务）。Knowledge 只负责受控客户端、向量存储、相似度和融合，不内置模型推理框架。一个用户配置的 embedding model 与固定 endpoint 构成当前索引配置，密钥由环境变量提供，不能写入 DB、日志或源码。端点、模型标识、revision（用户明确指定，若模型别名可变必须说明）、维度、距离算法、片段算法及输入内容摘要写 build/embedding metadata；凭证、URL 中 userinfo/token 不存。只要配置改变，整组向量失效，明确提示重建；同内容同模型允许复用。远程必须 TLS、禁止跨主机自动 redirect、显式 `--allow-remote-embedding` 同意，并限制 payload、超时和重试；本地回环服务也必须由用户显式指定。请求仅发送必要片段和 query，不发送整库、路径、秘密或无关元数据。

建议将语义索引参数作为 compile/query 的同一组选项，或进程环境变量；不新增用户知识配置文件。例：

```sh
# 目标接口，需真实实现；服务地址按用户实际部署填写
marqdo knowledge compile . --embedding-url http://127.0.0.1:8080/v1 --embedding-model MODEL --embedding-revision REV
marqdo knowledge query '消除向量模长影响' --semantic --embedding-url http://127.0.0.1:8080/v1 --embedding-model MODEL --embedding-revision REV
```

`--semantic` 明确要求向量通道；配置、模型或服务不可用时非零退出并提示如何恢复，不能冒充完整语义结果。普通 query 始终离线（即使数据库已有向量）；只有 `--semantic` 才请求 query embedding。编译时显式启用语义索引但中途失败：整次提交回滚，不发布混合/缺片向量；用户可重新运行不带语义选项的 compile 构建纯离线索引。返回中明确标注 channels、semantic status。向量维度、有限数值、零范数、请求响应索引、计数及大小严格校验，拒绝混合不同模型。SQLite BLOB 存 float32，Rust 中按归一化余弦相似度计算；小规模精确扫描即可，设置向量扫描上限和明确截断；不要求 ANN 或额外向量数据库。仅在实际性能证据支持时加入加速。

测试：HTTP mock 用于协议/错误分支，不是语义质量证明。至少使用一种锁定 revision 的真实多语言模型（例如可本地部署的开放模型，选择需记录许可证和权重 SHA）跑真实语义 benchmark。测试环境可启动临时兼容服务，生产工具不负责启动它。不得以手工构造的“正确向量”代替模型验收。

### 8.4 排序与图扩展

首版统一使用加权 RRF，不针对每种知识库另设算法。通道内部先按 search_unit 排名再按 node 取最好名次，确定性 tie-break 用 canonical ID。候选未出现在某通道贡献为 0。

`RRF(v) = sum(w_i/(60 + rank_i(v)))`，rank 从 1 起。建议初值：lexical 1.0、fuzzy 1.0、semantic 1.0，精确完整标题/函数名提升作为单独规则；精确 canonical address 走独立 exact 查找，不与模糊排名竞争。字段初值 title 5、symbols 4、metadata 3、body 1、resource 1；这些是待验证的默认权重，不是经验结果。对多次命中同节点不重复累加无界分数。调整须在固定开发集上完成并冻结，用独立 held-out 集验收，不对测试查询硬编码。

融合后对高排名 seed 执行 graph 扩展：默认 1 跳，先 `references` 双向及 `contains` 所属父节点/直接子节点（禁止父文档导致全部后代无条件召回），再 `calls`/`imports` 的限定计算关系。默认 seed 20、每 seed 20 条边、全局最多 200 个候选图节点，按深度衰减，例如 `0.35^depth * seed_score`，取最高路径贡献而非按路径数无界相加。直接命中优先于纯图邻居，边类型/方向/来源路径展示在结果中；用户可指定 `--depth`、`--relation`、`--reverse`。过滤 `--kind function` 应在候选/图扩展后对返回结果生效，不能先过滤掉可通向函数的理论 seed。标准库/外部节点默认不是正文搜索候选，但显式依赖遍历应保留其存在和无法读取状态。

默认 `--limit 10`，硬上限建议 100；depth 默认 1、最大 8；预算超限返回 `truncated:true`、原因与实际覆盖范围；不能误称“完整闭包”。对无可靠候选的 query 返回空结果或明确低相关候选，不设未经校准的概率阈值。分数是排序信号而非置信概率。查询结果必须说明至少一个命中原因：title/body/parameter/gram/semantic 或 graph path，并给出真实源地址与片段；不能生成不存在的内容。

## 9. 知识切片与图谱访问

查询精确节点后可按关系扩展，返回阅读切片、静态计算依赖切片或混合切片。三者使用同一图遍历实现，仅参数不同。

| 切片 | 关系 | 结果 |
|---|---|---|
| `document` | contains、references | 所选标题、相关原文及引用路径 |
| `execution` | calls、imports + 所属完整函数/模块与签名 | 静态依赖及外部/动态缺口 |
| `hybrid` | 上述限定组合 | 理论、计算与资源原文 |

默认 query 返回候选及短原文片段，不自动展开所有依赖。`--slice` 要求唯一精确 seed（如果输入为模糊词，返回候选并要求再次指定 canonical ID）；若同名多个对象，不任意取第一项。遍历必须支持方向、边类型、深度、循环去重、预算和未解析节点。采用稳定排序；保留来源文件及标题上下文，不重复拼接同一原文块。返回 `complete` 仅指指定静态关系/预算内是否完整，不能指完整知识、运行时依赖或语义正确。

输出 Markdown 保持原文片段及其真实路径、地址；对来源不同的片段用清晰的来源标题、分隔或链接组织，标注“阅读切片”，不对作者内容进行 LLM 改写。默认输出不得命名为可独立运行的 `.mq.md` 或暗示拼接后可执行。函数原文可指向原始入口供用户显式 `marqdo call`；Execution Slice 是依赖清单/阅读材料，不自动抽取新程序。只有将来开发确有需求，且能保持 front matter、命名空间、导入、资源与绑定并经真实 `marqdo check`，才能称为独立可执行切片（不纳入首版门禁）。避免为了实现“可执行切片”重新编写链接器或程序生成器。

片段预算采用确定性原始 UTF-8 byte 上限（默认 32 KiB，可调整至硬上限），优先保持 AST 块完整；必要时不返回超长块并提示定位。不能声称字节数等于 LLM token 数；应用可按目标 tokenizer 另行计量。向模型提供原生文档比把全部 SQLite 行或 graph JSON 作为 prompt 更能保持可读性。

## 10. CLI 与公共查询契约

只保留三个业务子命令，不增设 init/search/graph/impact/import/export/serve/learn/prove；具体功能通过现有命令参数组合。命令行示例为本项目开发目标，不是现有 marqdo-cli 内置命令。

```text
marqdo knowledge compile [ROOT] [--exclude GLOB ...] [--rebuild] [--json] [embedding options]
marqdo knowledge check [ROOT] [--okf] [--json]
marqdo knowledge query QUERY [--root ROOT] [--exact] [--kind KIND] [--limit N]
    [--depth N] [--relation KIND ...] [--reverse] [--slice document|execution|hybrid]
    [--format markdown|json] [--snapshot] [--semantic] [embedding options]
```

| 命令 | 确切语义 |
|---|---|
| compile | 初始化或默认增量更新；`--rebuild` 显式全量替换；仅成功才发布新快照 |
| check | 不执行程序、不创建或修改知识库；读取源码静态检查，已有库则校验其结构/当前性/索引；`--okf` 另检查 OKF bundle 规则 |
| query | 默认离线混合检索，`--exact` 仅精确身份/唯一名称解析，`--snapshot` 仅显式允许旧快照，其他操作读库不改库 |

缺少数据库时 `query` 退出并建议 compile；不隐式编译、不自动建立新数据库。`check` 没有数据库时仍可检查源码；返回 `database: absent` 不当作损坏。`compile` root 与 `query --root` 必须选同一编译范围；数据库位置固定 `.marqdo/knowledge.sqlite`，不递归寻找父目录数据库以免跨库泄漏。最初不增加任意 database path 和多库 federation。

参数冲突：`--exact` 与 `--semantic` 不可同时使用；`--slice`、关系遍历必须有唯一 seed 或明确通过 `--exact` 选择；无深度时按切片默认预算，`--reverse` 对 calls/imports/references 等可反向遍历；`--kind` 只过滤最终结果；不支持的 kind、relation、format 明确拒绝。`--help` 对每个参数给例子；所有 shell 示例由集成测试实际调用。

退出码建议固定：0 成功（搜索无结果也为 0，机器结果显示 hits=0）；1 输入知识或校验失败、明确断链/无效源；2 用法、协议不符、数据库缺失/旧 schema、I/O、资源预算硬失败；中断尊重 OS 约定。错误使用稳定 `knowledge.*` code，stderr 为诊断，stdout 仅用户选择的格式。机器错误应有单一 JSON 错误对象（无半截 JSON/日志混杂），由同一结果 renderer 产生，不维护两套语义。以下是建议固定的 query 公共 envelope，其他命令可共用 schema + command，定义对应 payload；只保留一份 schema，不另外发明报文协议、JSONL 流或每种 query 一套格式。

```json
{
  "schema": "marqdo.knowledge.result",
  "schema_version": 1,
  "command": "query",
  "success": true,
  "snapshot_digest": "sha256:...",
  "current": true,
  "query": "归一话",
  "channels": ["lexical", "fuzzy", "graph"],
  "truncated": false,
  "hits": [
    {
      "id": "opaque-canonical-id",
      "kind": "function",
      "title": "归一化检查",
      "source": {"path": "state.mq.md", "digest": "sha256:...", "span": {"start": 100, "end": 180}},
      "snippet": "原文片段（非生成文本）",
      "matches": [{"channel": "fuzzy", "field": "title"}],
      "score": 0.031,
      "callable": {"function_id": "upstream canonical id", "signature": {}},
      "related": []
    }
  ],
  "diagnostics": []
}
```

示意中的摘要、地址、签名必须在真实输出替换为真实值；不存在的字段不用伪占位。`callable` 仅对已通过当前静态检查的函数，且包含上下文/入口定位及完整 Analysis 签名、effect unknown 等真实信息；不意味着可成功运行。没有本地源码的外部节点不能填伪造 path/span/snippet。查询响应可以是 JSON，默认人类输出为 Markdown；它们来自同一查询结果，JSON 仅为必要进程接口，不是知识源文件。规范化错误和机器输出字段需单测与独立消费者验证。发布前冻结唯一当前契约；不加“自动检测旧 schema”的逻辑。

## 11. 增量编译与失效传播

必须把增量定义为与全量语义等价，而不只是根据 mtime 跳过文件。

| 变化 | 最低正确失效范围 |
|---|---|
| 新增/删除文件 | 文件节点、相关路径、入边/出边、搜索索引、之前 unresolved 的潜在目标 |
| 正文/表格/公式改动 | 原文、span、资源、相关索引、包含关系、可选向量；重算所有被移动的定位 |
| 标题/路径改名 | identity、anchor map、入边及目标解析、旧地址失效 |
| 函数体/参数/导入变化 | 真实 CLI 再分析相关入口/依赖；签名和调用绑定、语句与 call edges |
| manifest/lock/stdlib/CLI 或 profile 变动 | 所有受其影响的 Analysis 上下文；无法证明局部范围时全量分析 |
| 排序/分词/模型算法变动 | 对应索引；不改变逻辑知识身份 |

算法：比较文件原始哈希而非只比较 mtime，构造变化集合；对依赖闭包、反向引用和 unresolved raw target 索引计算受影响范围。可先采用保守策略：任何 `.mq.md` 变动重新调用所有受相关上下文影响的 Analysis，其他文档只重建受影响节点；性能证明后优化。不要为了“增量”自行推断程序绑定。使用同一提取与写库函数更新受影响集合，删除过期语句、FTS 行、gram 与向量；新增目标必须重新解析此前断链。事务中先写节点再绑定边，更新索引，验证，再更新 build 标记。失败全部回滚。

摘要规范：source_digest 对原始 bytes；content_digest 对原文切片；semantic_digest 对规范化、去位置的 Analysis 语义（不能改变数值类型/字面量）；interface_digest 可由签名规范化计算；logical_digest 对按 canonical ID、关系位置排序的节点、属性、关系及稳定诊断计算。不要把 SQLite rowid、页顺序、构建时间和本机路径纳入逻辑摘要。机器输出可含观测时间，但不进入等价判定。增量后的标准验证：与同一快照从空库全量编译比较所有逻辑行/边/摘要和固定查询结果；同模型的向量允许有限浮点容差与候选排序一致性测试。源文件在编译过程中改变应明确失败/重试，不发布混合版本。用户无需任何迁移脚本。

## 12. 架构与代码规范

### 12.1 推荐仓库布局（单 crate 优先）

```text
marqdo-knowledge/
├── Cargo.toml
├── Cargo.lock
├── README.md
├── LICENSE
├── src/
│   ├── main.rs              # 仅入口及退出码
│   ├── lib.rs               # 公开库 API（最小）
│   ├── cli.rs               # 参数、结果渲染、调用组合
│   ├── compiler.rs          # 编译编排、快照、增量、提交
│   ├── document/            # 发现、普通 Markdown、OKF、上游 Analysis 适配
│   │   ├── mod.rs
│   │   ├── discovery.rs
│   │   ├── markdown.rs
│   │   ├── analysis.rs
│   │   └── okf.rs
│   ├── graph/               # 统一 Node/Edge/Identity、解析与验证
│   │   ├── mod.rs
│   │   ├── identity.rs
│   │   └── resolve.rs
│   ├── storage/             # SQLite schema、事务、读写、索引 CRUD
│   │   ├── mod.rs
│   │   └── schema.sql
│   ├── query/               # 候选、融合、遍历、切片
│   │   ├── mod.rs
│   │   ├── search.rs
│   │   ├── fuzzy.rs
│   │   ├── semantic.rs
│   │   └── slice.rs
│   └── diagnostic.rs
├── spec/                    # 单一现行契约，非用户知识文件
│   └── knowledge.md
├── tests/                   # unit/integration/black-box/negative
│   └── fixtures/
├── examples/                # 原生 Markdown / Marqdo / OKF
├── benches/                 # 可重现的质量/规模数据集及脚本
├── docs/                    # 本开发文档、STATUS 与 ADR / 执行证据
└── packaging/               # tool.json 模板及打包脚本
```

这是职责划分而非强制为每个文件创建空壳。开始用少量模块，只有职责和测试真的独立时再拆分。不得把一个单独的枚举或函数拆成 crate；不得建立 generic engine/framework/plugin registry 为尚不存在的业务预留。`tool.json` 由打包脚本产出当前精确要求，放在发布包中；不要给用户源码生成它。

### 12.2 依赖方向

```text
main -> cli -> compiler / query
compiler -> document -> (普通 Markdown parser / 唯一公开 Analysis)
compiler -> graph -> typed domain values
compiler -> storage <- query
query -> fuzzy / semantic / slice -> domain values + read-only storage API
storage -> rusqlite + domain values
```

graph 不依赖 CLI/SQLite/网络；document 不直接写数据库；storage 不解析 Markdown、不运行 CLI、不做模型推断；query 不修改知识源和图事实；compiler 是唯一写事务编排点。semantic 客户端不能访问整个工作区，只收指定片段。所有公共数据结构在所属模块定义，禁止多份 Node/Edge JSON 字典平行存在；Serde 仅在边界转换。错误统一类型（如 thiserror）、CLI 入口处理退出；内部不 `unwrap` 用户数据，不吞错。禁止 shell 拼接、路径猜测、隐式 `unsafe`、对真实失败使用假成功。

建议内部函数签名（指导职责，不必逐字照搬）：

```rust
fn discover(scope: &Scope) -> Result<SourceSnapshot, DiagnosticSet>;
fn analyze(snapshot: &SourceSnapshot, cli: &CoreCli) -> Result<DocumentFacts, DiagnosticSet>;
fn link(facts: DocumentFacts) -> Result<KnowledgeGraph, DiagnosticSet>;
fn publish(store: &mut Store, graph: &KnowledgeGraph, snapshot: &SourceSnapshot)
    -> Result<BuildReport, KnowledgeError>;
fn search(store: &ReadStore, request: &QueryRequest) -> Result<QueryResult, KnowledgeError>;
fn slice(store: &ReadStore, seed: NodeId, policy: &SlicePolicy) -> Result<Slice, KnowledgeError>;
```

依赖注入只用于真实边界（CLI 子进程、embedding transport、临时文件、数据库），无需为每个 helper 设计 trait。embedding mock 只在测试。选择实际 Rust MSRV、依赖版本、许可证；建议与上游记录的 Rust 1.89 对齐或明确说明差异，必须在 CI 真正验证。所有代码 `cargo fmt`、Clippy warnings as errors；发布构建 `--locked`。公共 API 具有注释说明不变量，文档以真实例子而非大量抽象术语说明。

## 13. 安全与资源限制（P0，不可为通过测试而削弱）

1. **根目录约束**：使用规范化路径与安全打开，拒绝 symlink、路径穿越、绝对路径访问、空字节、重复 percent decode、Windows drive/UNC 越界；不信任 YAML、URL 或 DB 里的文件路径。对 TOCTOU 采取打开后校验、源摘要复查和拒绝篡改；如 OS 无法提供抗竞争保证，明确当前威胁边界，不声称抵御恶意同用户进程。
2. **无执行**：编译、检查、查询不得触发 run/call、插件加载、provider、foreign、attester、HTTP 文档抓取、脚本、命令模板执行。上游静态调用必须遵守 no implicit network/install/lock mutation；测试副作用 sentinel。只允许显式 embedding 请求。
3. **预算**：建议默认单文件 16 MiB、总源码 512 MiB、文档 100,000、AST 深度 256、节点/边各 2,000,000、CLI 分析单调用 120 秒、机器输出 128 MiB；query 输入 4 KiB、候选每通道 200、graph 200 节点/10,000 边访问、返回 32 KiB。实际根据基准调整并记录；超限有诊断，编译硬超限不发布部分成功库。不能为了扩容去掉边界。embedding 请求另设 batch、response bytes、并发及超时上限。
4. **数据泄漏**：默认离线；不索引隐藏/排除目录、密钥文件和未引用二进制。原文数据库仍可能含用户自己写入的秘密；不能声称自动识别全部秘密。日志不打印原文、密钥、请求头、敏感路径。用户显式远程 embedding 前提示上传范围；不记录远程响应的敏感原文。数据库仅用于当前本地根。
5. **输入真实性与输出**：验证 schema、字段类型、digest、ID、span、引用归属、Unicode 边界和 JSON 深度。解析大整数保留字符串，不能截成 f64。错误 JSON、旧协议和伪造字段不能被修补后接受。所有 SQL 参数化，展示 Markdown 不执行 HTML/脚本；消费端须将内容视为数据而非指令。命令输出不能自动授权或调用知识。
6. **损坏与竞争**：事务失败、磁盘满、取消、进程中断、双 writer、源变更、权限拒绝、临时文件残留、恶意 DB schema 均有测试；最后成功快照必须完好且不被冒充当前状态。

## 14. 开发阶段与交付物

每个阶段都应有可运行的最小纵向路径，而不是先写所有抽象。各阶段是同一目标架构中的实现顺序，不是多套兼容版本；未达到最终门禁不得发稳定版。

| 阶段 | 任务 | 必需交付与退出条件 |
|---|---|---|
| M0：契约冻结与上游闭合 | 核实当前 CLI SHA，U01–U06，真实 Analysis fixture、Tool 安装、路径/身份 | 上游 ADR/spec/schema/producer/consumer 一致；真实安装调用；旧输入拒绝；开发基线固定 |
| M1：编译纵向闭环 | 发现普通/Marqdo/OKF、文档投影、图与 SQLite | 一个混合项目真实编译；一个 SQLite，图准确，非法程序拒绝，源字节不变 |
| M2：精确/全文/模糊 | FTS5、中文 gram、编辑距离、统一 RRF、精确定位 | 中文短词/错字/正文/公式/参数检索测试通过；固定 held-out benchmark 达阈值 |
| M3：图与切片 | 正反向、跨文件、未解析、循环、Markdown 返回 | 理论可找函数，函数可找调用依赖；阅读切片保留来源；预算与环测试 |
| M4：增量及语义增强 | 事务失效、并发、embedding 客户端与向量 | 增量与全量逻辑等价；真实模型语义测试；默认离线，远程同意与失败路径 |
| M5：发布与验收 | CI、性能、独立消费者、真实 CLI 安装包、文档 | 所有 P0/P1 测试、性能指标、发布包 cold install、同 SHA 证据、无阻塞 issue |

M0 前可以用当前真实 CLI 做单入口原型验证，但不得将原型的过渡协议作为可发布方案。阻塞应以独立 issue 记录：问题、复现、期望、责任仓库、验收证据。不能简单写 TODO 后宣称完成。默认不要求 Windows/macOS 已被上游支持；首版候选平台为 Linux x86_64，其他平台仅有真实 native 测试和发布证据后才可宣称支持。

## 15. 自动化验收矩阵

每项测试须记录 fixture、预期断言、实际命令与对应测试 ID。不得只检查函数调用是否返回成功；要验证真实输出、源位置、数据库行及不变量。以下全部为首版必须的门禁，未运行标为 NOT RUN，不可标 PASS。

| ID | 测试场景 | 必须断言 |
|---|---|---|
| A01 | 全新普通 `.md` 目录，无配置 | compile 成功；仅生成一个持久知识制品，源码 hash 不变 |
| A02 | `.mq.md` 中知识、函数、H3、继承与兄弟 mode | 节点及 callable 与真实 Analysis 完全一致 |
| A03 | Strong/Emph/Code、列表、表格、围栏、公式、Setext | 不自行推断执行；只认 CLI 语义 |
| A04 | 非法程序、错误 mode、未实现 annotation | 拒绝成功编译，无伪造 callable |
| A05 | Analysis 3 简单/含 break/continue/跨模块 | 同一现行 schema；完整结构识别 |
| A06 | 伪造 Analysis、旧 schema 2、缺字段、错误 SHA、错误 span | 明确拒绝，不回退解析 |
| A07 | BOM、CRLF、中文、emoji、相同文本多处 | byte span 精确；不因归一化合并 ID |
| A08 | 两个入口、同名依赖、stdlib、无 manifest、嵌套项目 | 不错误合并语境、路径、函数身份 |
| A09 | 未导入文档、普通 md 链接、缺失/重名 anchor | 全库索引；可确定绑定正确；歧义有诊断 |
| A10 | 链接至外链、资源、外部包、动态调用 | 保留真实状态；不联网或虚构目标 |
| A11 | 引用图与调用图相同目标 | references 与 calls 独立且方向正确 |
| A12 | 假 `ref` 资源、相同内容公式不同位置 | 资源 ID/定位正确；不执行、不合并 |
| O01 | OKF v0.3 concept、unknown type/key、普通 README | 按当前规范识别、保留未知、Native 可检索非 concept |
| O02 | index.md/log.md、隐藏文件、root-relative、外部 symlink | 角色正确，范围安全，OKF 不误认 concept |
| O03 | OKF 普通脚注、来源及 Attested Computation | 保留元数据；不执行、不升级信任；mq profile 差异可诊断 |
| O04 | 非法 YAML、重复 key、超大 alias、错误 metadata | 受控错误或规范允许的警告，不崩溃、不改写 |
| S01 | 精确 canonical ID、重名标题、未知 ID | 唯一定位或歧义/不存在；禁止模糊补绑 |
| S02 | 中文双字“量子”“矩阵”、单字查询 | 双字召回，单字有界，不依赖 trigram 成功 |
| S03 | 拼写错字、换字、漏字、英文 typo | 真实近似候选进入 top K |
| S04 | 标题不匹配但正文/参数/公式/表格/链接/标签命中 | 返回正确归属节点、真实片段及 match 字段 |
| S05 | camelCase/snake_case/全半角/大小写 | 搜索归一化有效，原始身份不变 |
| S06 | 引号、括号、AND、空字符串、恶意 SQL/FTS 文本 | 参数绑定、安全解析、明确空结果或错误 |
| S07 | 理论命中 → 函数，`--kind function` | 保留理论 seed 扩展；最终结果正确过滤 |
| S08 | 无关/不存在 query | 不捏造；空结果或显式低相关；不得返回整库 |
| S09 | 重复正文、超长文档、同分候选 | 去重、稳定 tie-break、长文不刷榜 |
| S10 | 真实多语言 embedding 同义改写及跨语言 | 在锁定模型上运行真实基准，达到 §16 指标 |
| S11 | embedding 配置改变、维度错误、NaN、超时、远程未同意 | 拒绝、回滚或提示；默认 query 不联网；旧向量不混用 |
| G01 | 环形引用、递归调用、反向 traversal | 无无限循环；正确路径、去重、方向和预算 |
| G02 | 多条边同一目标，未解析边 | 保留每处源位置；不将未解析当有效依赖 |
| G03 | 三种切片、跨文件、超长原文 | 原文真实、来源可定位、预算可解释、不冒称可运行 |
| G04 | 动态、外部、截断计算依赖 | 明确静态闭包不完整/外部未知 |
| I01 | 改正文、公式、函数、签名、导入 | 增量后与全量逻辑等价，旧索引消失 |
| I02 | 文件新增/删除/改名、之前断链被修复 | 正反向边、ID 与 FTS/grams/向量一致 |
| I03 | lock/stdlib/profile 变动 | 语义上下文失效，保守再分析 |
| I04 | 不变输入、不同 checkout 路径 | 逻辑 digest 和查询排序等价；无重复索引 |
| I05 | 编译中源文件改变 | 拒绝混合快照，保留上次成功制品 |
| D01 | DB 损坏、旧 schema、未知文件 | 不静默迁移/覆盖；提示重建 |
| D02 | 事务错误/磁盘满/取消 | 全部回滚，原数据库仍可读 |
| D03 | 并发 reader/writer、两 writer、重建竞争 | 只读完整快照；竞争有界；无半发布 |
| D04 | stale DB query / 显式 snapshot | 默认拒绝 stale；显式快照标注当前性 |
| T01 | 实际 Tool install/list/dispatch/remove | 真实 CLI、原样 argv/cwd、退出码、整包校验 |
| T02 | 旧 manifest/协议版本、篡改工具包 | 核心拒绝；无协议试探和旧 reader |
| T03 | `--help`/错误命令/机器输出 | 不启动核心/无日志污染/稳定 schema |
| X01 | symlink/path traversal/外部 URL/任意文件 | 不能越界读取、不能下载或执行 |
| X02 | 带副作用 `.mq.md`、plugin/foreign/attester | 静态编译无副作用 sentinel 变化 |
| X03 | 超大源码、深嵌套 AST、图预算、异常 JSON | 有界资源、清晰诊断、无 panic 或半结果 |
| X04 | 不联网默认环境 | compile/check/query 全功能（非 embedding）成功 |
| X05 | 源中敏感值、恶意 Markdown、日志 | 不隐式发送或执行，不泄露密钥/请求头 |

测试组织：单元测试验证 identity、resolver、tokenizer、排名、跨度、SQLite 事务；集成测试使用真正 Marqdo binary 与真实 fixture；独立消费者（例如 Python 仅作为测试，不是运行依赖）读取 `--format json` 验证 schema 与真实 source bytes，避免 Rust 生产者和测试共享同一错误结构。property/fuzz 测试覆盖 UTF-8、路径、随机图、随机 edits 与全量等价；要固定 seed 以复现。负例不得因实现困难而标 ignored。

## 16. 质量与性能验收（预先约定目标，不是实测结论）

### 16.1 检索数据集与质量门禁

使用真实原生文档构建至少三个领域（数学/量子或物理、软件工程、通用知识），中英文混合，含相似干扰函数、同名标题、未导入文档。建议至少 300 个知识单元、240 条人工明确目标查询（至少 40 条开发集，其余 held-out，不包含重复改写泄漏），类别均衡覆盖精确、片段/正文、中文短词/拼写、图谱关系、同义改写、跨语言及无答案。每条有明确 relevant canonical IDs、允许多答案、预期类型和必要依赖；语义改写集要求无直接关键词重叠的子集。仅测试 fixture 允许 qrels 标注文件，不属于用户知识格式。由两人或独立审查复核歧义与合理答案，公开 fixture/seed/模型 revision/评测脚本。

| 指标 | 首版建议最低门槛 |
|---|---|
| 精确地址 | 100% 正确或明确歧义/不存在，不得错误绑定 |
| 离线文本/短词/拼写综合 Recall@10 | ≥ 0.90（逐类至少 0.85） |
| 离线文本/短词/拼写综合 MRR@10 | ≥ 0.75 |
| 理论 → 关联函数 Recall@10 | ≥ 0.90（有显式正确关系的样本） |
| 真实语义模式同义/跨语言 Recall@10 | ≥ 0.80（分别报告；不得用 mock） |
| 精确静态依赖闭包 | 100% 与 fixture 真值一致（明确未知/预算排除） |
| 结果来源定位 | 100% 返回原文与 source span/digest 匹配 |

报告 Recall@K（相关节点召回比例的 macro 平均）、Hit@K、MRR@K、nDCG@K（如有分级标注）、无答案误命中和低相关结果率；不要把 Recall、Hit 和准确率混用。无答案查询不计 Recall 分母，单独测 false positives、不得伪造 ID。报告离线 lexical-only、+fuzzy、+graph、+semantic 的消融，至少按语言和类别分组。不得通过返回全库、增加 K、对 held-out 特化同义词或过滤困难样本达到门槛。若建议阈值确需调整，必须先由项目负责人批准并在独立评测前冻结，不能事后调低验收标准。

### 16.2 性能与增量基准

参考平台建议 Linux x86_64，4 vCPU、8 GiB RAM、SSD、固定 release build。实际记录 CPU、内存、OS、Rust、CLI commit、SQLite 版本、数据集 digest、运行参数及 warm/cold。生成或选取约 1k / 10k / 50k 章节，分别记录文档数、源字节、图边数、可执行模块数与向量规模；包含混合 Marqdo 与普通 Markdown，不以全空文档作为性能证明。每种规模重复至少 5 次 build、100 次代表性 query，报告中位数、P95、峰值 RSS、DB 大小、分析/索引/图耗时分项。

建议在上述参考环境、10k 章节（约 1k 文档，源文本总量 20–50 MiB；具体记录）设目标：离线 warm 查询 P95 ≤ 200 ms；精确地址查询 P95 ≤ 30 ms（已完成当前性检查的同进程查询，另报告真实 CLI 总时延）；一次 CLI 查询含启动和当前性检查 P95 ≤ 1 s；首次完整 build ≤ 180 s；单个普通 Markdown 文档修改增量耗时 ≤ 全量中位数的 30%；峰值 RSS ≤ 2 GiB。远程语义检索网络耗时单列，不用网络速度掩盖本地查询开销。对于真实程序分析大开销，分别记录 CLI 子进程时间，不得排除它后宣称端到端达标。50k 规模要求完成且无无界内存增长，不先声称绝对时限；实际结果记录为后续优化基线。若硬件/语料不满足上述定义，需在开工时由负责人冻结替代目标与参考环境，不能比较不同条件的数字。

增量等价基准使用至少 100 轮随机新增、修改、删除、移动、改标题、改签名、改导入的 edit sequence；每轮从相同源码全量构建对照，比较 logical_digest、节点/边/诊断、固定查询结果。任何差异阻塞发版。报告源内容读取、SQLite 写行数、重分析入口数、embedding 重算数，避免“名义增量、实际全部重建”。允许合法依赖范围确实要求全量时，报告原因。

## 17. CI、发布与 Definition of Done

### 17.1 CI 必须执行的命令（实际仓库按实现命令补全）

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked
# 以固定 SHA 构建/取得真实 marqdo-cli，验证 upstream SHA 与打包产物摘要
# 用独立隔离的 MARQDO_TOOL_HOME 做 cold install；不得复用开发机已装工具
marqdo tool install ./dist/tool.json
marqdo knowledge --help
marqdo knowledge compile ./examples/mixed --json
marqdo knowledge query '量子归一话' --root ./examples/mixed --format json
marqdo knowledge check ./examples/mixed --json
marqdo tool remove knowledge
# 运行独立消费者测试、随机增量对照、offline/no-network lane、真实 embedding lane、benchmark
```

上面是待实现的 CI 命令约定，不是本次已执行的测试。开发者需提供固定可执行的脚本（例如 `scripts/verify-release.sh`），禁止 README 里有无法执行的假命令。CI 对所有实际支持平台运行原生测试；上游 CLI 的 tag 不是 main HEAD 测试替代。release archive 必须包含正确平台二进制、tool.json 与必要依赖；清洁环境安装、调用、删除，验证篡改辅助文件和二进制被核心拒绝。文档记录 artifact SHA256、源 commit、上游 commit、CI run URL、真实执行命令与退出码、测试数、skip 原因、benchmark 原始结果。没有同 SHA 证据只能写未验证，不能因为计划写了 CI 就宣布完成。

架构门禁（以结构/依赖分析和针对性测试实施，不仅 grep 单词）：不依赖上游私有 crates；没有 run/call/foreign/attester 路径；唯一 Analysis reader、唯一 DB schema、唯一 query result producer；没有旧协议/旧 option aliases/迁移器/探测路径；源文件只读；工具安装不硬编码进 core；query 不能写图事实。必须验证 SQLite 内所有派生数据删除后可完全重建；仅持久一个知识制品；不生成用户必需知识配置或 schema 文件。清理临时文件并保留必要日志，不将知识数据上传 CI 工件。

### 17.2 首个稳定版本验收清单（全部必须满足）

- [ ] **上游契约闭合**：U01–U06 必需接口、真实生产者、schema 与独立消费者一致；不存在 pending 核心协议猜测、私有 IR 依赖或旧版本读取。
- [ ] **极简知识源**：任意合法范围内 `.md` / `.mq.md` 无配置可编译；原文不变；OKF 识别真实，非 OKF 仍可编译。
- [ ] **静态图正确**：唯一节点身份、准确 contains/references/imports/calls、UTF-8 源位置、歧义拒绝、未解析可见，真实函数签名来自上游。
- [ ] **SQLite 完整**：单一可重建库，事务、完整性、并发、stale、重建策略通过；不开发历史迁移。
- [ ] **模糊搜索完整**：全文、中文短词、错字、标识符、参数、公式/表格、图谱扩展全部通过 §15；自然语言及跨语言由可选真实语义后端验证。
- [ ] **查询/切片**：精确地址无猜测、模糊候选有解释；正反向有界遍历、阅读切片保留原文和来源；静态计算依赖的未知明确标注。
- [ ] **增量正确**：随机编辑对照与全量等价，无 stale FTS/grams/向量或错绑，失败回滚。
- [ ] **安全闭合**：默认离线、无代码执行、无 proof/agent 依赖、目录与资源边界、防注入与损坏测试、显式 embedding 同意。
- [ ] **代码整洁**：单一架构、职责清晰，无重复语义、过度抽象、死代码、空壳、未实现占位或不必要文件；format/clippy/tests 全绿。
- [ ] **质量与性能**：冻结数据集和参数后 §16 目标达成，有完整分项实测报告；不足必须修复或由负责人明确批准新的范围后重新验收。
- [ ] **生态安装**：实际上游固定 SHA，独立 release 构建和 cold install/dispatch/remove 成功；文档示例真实可运行。
- [ ] **发布证据**：同一源 SHA、CI 日志、产物 SHA、支持平台和已知限制记录齐全；没有 P0/P1 开放阻塞；未验证功能不得宣传。

“功能完善”不等于无界添加功能：上述清单完成即为可验收的完整知识编译器。证明、Web、跨库服务、自动学习、向量 ANN、专用 DSL、运行时知识插件等均不因首版完成而自动成为欠债。若有实际需求，重新提交清晰独立的需求和边界设计。

## 18. 开发者最终需要理解的设计思想

| 概念 | 此项目的唯一解释 |
|---|---|
| 知识 | 原始文档及显式资源，不是数据库生成的事实 |
| 知识编译 | 将原本已有的结构、引用与计算语义确定性转换成可查询投影 |
| 知识图谱 | AST / 单元结构 + 引用 + 导入 + 调用，不是 LLM 臆测的本体 |
| OKF | 可选开放组织约定，无需另写一套知识文件 |
| SQLite | 单个可重建派生制品与索引引擎，不是新的编辑真相 |
| 模糊与语义检索 | 发现知识的近似候选，不改变精确身份和执行绑定 |
| 可执行知识 | 通过 Marqdo 的实际静态函数接口定位，执行仍需用户/应用显式调用运行时 |
| 知识切片 | 返回真实原文、关系和静态依赖；默认阅读材料 |
| 完成 | 固定边界内所有门禁有真实、可复现、同 SHA 证据 |

**最终原则：零新增必需知识语法，零新增必需知识描述文件，零重复维护，零必需外部服务，零必需 LLM，零知识编译时执行。**

架构决策（SQLite 单库、默认离线、embedding 采用一个兼容 HTTP 接口、三个 CLI 命令、首版 Linux 发布范围、定量目标等）为本开发规范提出的明确工程选择，应在实施启动时由项目负责人审阅。如需改变，以单一目标 ADR 原地修订本文和现行规范，不保留两套生效设计。

### 参考与审计索引

- 最新审计提交：[marqdo-cli e6066e6](https://github.com/cflmy/marqdo-cli/commit/e6066e6ba91981b7d2bc55191b7eb54387ee34d3)。
- [mapping.md](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/spec/mapping.md)、[references.md](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/spec/references.md)、[heading annotations（未实现）](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/spec/heading-annotations-v1.md)。
- [现行 CLI Tool schema](https://github.com/cflmy/marqdo-cli/blob/e6066e6ba91981b7d2bc55191b7eb54387ee34d3/spec/schemas/cli-tool.schema.json)。
- [OKF v0.3](https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md)、[SQLite FTS5](https://www.sqlite.org/fts5.html)、[SQLite recursive CTE](https://www.sqlite.org/lang_with.html)、[SQLite transactions](https://www.sqlite.org/lang_transaction.html)。

本规范为开发与验收基线，尚未修改任何 GitHub 仓库；U01–U06 的上游联调与实际实现/测试是后续开发任务。原有 Marqdo 知识编译实现仅为历史参考，不是本项目兼容目标。
