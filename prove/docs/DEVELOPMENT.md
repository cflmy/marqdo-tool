# Marqdo-prove 开发规范：可组合的原生数学知识证明

> 状态：目标设计 / 待实现；不是现有功能说明或测试报告。  
> 审计日期：2026-11-25。上游基线：`cflmy/marqdo-cli@e6066e6ba91981b7d2bc55191b7eb54387ee34d3`。  
> 适用对象：新建 `marqdo-prove` 仓库的开发者、审查者、测试人员。本文是独立规范，不要求阅读任何设计对话。  
> 规范用语：必须/禁止为发布门禁；建议为可替换的实现细节；后续为非首版目标。所有示例为目标行为，尚未联调执行。

## 0. 项目使命与最终范围

Marqdo 是以 Markdown AST 为语法基础的语言。同一份 `.mq.md` 可以承载解释、公式、链接与可执行程序。Marqdo-prove 的任务不是把 Lean 写进文档，也不是另造一门证明语言，而是让自然可读的数学知识在一个确定的形式化范围内，经过精确链接、定理组合和形式化核验后，成为其他文档可以继续引用的知识。

核心用户既包括人，也包括生成和维护文档的 AI。默认工作流中，人/AI 编写公式和知识链接；Prove 编译明确的数学命题，利用 Lean 已有的逻辑和证明搜索能力；Lean 核验实际命题；人/AI 阅读原文和结果。源文档本身仍能被普通 Markdown 渲染器阅读，无需学习 Lean。

**一份源码、一种文档约定、一套命题语义、一条证明核验路径。**

首个完整发布只承诺以下有限闭环：

1. 从有效的 `.mq.md` 知识 H2 提取显式选择的、定义域完整的整数数学命题；支持有限算术和逻辑公式。
2. 通过普通 Markdown 链接精确加载其他知识命题；依赖有向无环；支持跨本地文档、多层定理实例化、可实际使用的组合证明。
3. 使用固定 Lean 4 + Mathlib 环境生成并核验证明；能够保存、独立重放并重新链接证明；不要求作者维护 Lean 文件。
4. 在同一命题体系中支持一个很小的程序桥接子集：显式 Int 参数、纯整数直线赋值和最终 return；证明明确标为程序模型性质，不宣称验证整个 Rust Runtime。
5. 清晰呈现目标、定义域、前提、实际依赖、状态、原文位置、证书有效性；不支持或无法完成时保留正常的知识文档。

不以证明所有文档、所有数学命题、所有程序或所有自然语言为开发结束条件。不以提高自动证明数量替代可信性。不要求 CLI、Knowledge、View、Prove 相互依赖。首版不需要 LLM、向量模型、SQLite、服务器、SMT 服务或运行时插件。

## 1. 先审查缺陷，再确定架构

| 风险 | 必须采用的处理 |
| --- | --- |
| 公式只是排版，变量含义不完整 | 固定数学公式子集；显式量词和定义域；不从自然语言推断 |
| 文档中存在多条公式/示例 | 明确的目标选择规则；绝不默认选择最后一个公式 |
| 链接是导航，不是逻辑蕴含 | 只在证明依赖章节中识别；Lean 检查实例化与前提 |
| 已写下的理论并未证明 | 先递归核验依赖；缺失、失败、循环不可自动提升为公理 |
| 证明搜索绕过列出的定理 | 声明依赖是许可集合；报告实际依赖；专门测试确实使用链接 |
| 自动形式化证明了另一个问题 | 目标编译独立于证明搜索；公式 AST 到 Lean Prop 的映射固定；禁止重写目标 |
| 量词作用域、负号、指数、蕴含方向错误 | 明确优先级、类型规则、完整解析和正反向夹具 |
| 矛盾前提导致空真 | 展示前提；有非空证据才声称非空；不把条件命题当作无条件事实 |
| Lean 退出成功但依赖 sorry 或自定义公理 | 核验完整 proof term、命题和传递公理闭包；不接受日志作为证明 |
| 缓存或外部 .olean 伪造、过期 | 重新绑定源码和环境；仅重放可信数据，不执行外来 Lean |
| 数学模型正确但程序不同 | 分离数学命题与程序模型；限制映射；不冒充 Runtime refinement |
| 证明系统无限膨胀 | 规定有限子集、搜索预算、明确停止条件；后续扩展单独评审 |

不是每个问题都要通过增加子系统解决。首版禁止任意 Lean 源码嵌入、自然语言解析器、额外契约 DSL、通用符号执行框架、自研逻辑内核、证明知识数据库、插件式多证明器架构。

## 2. 与上游的契约：不新增 CLI 专用能力

### 2.1 审计依据与当前状态

锁定的上游提交：<https://github.com/cflmy/marqdo-cli/tree/e6066e6ba91981b7d2bc55191b7eb54387ee34d3>。在本次审计时，master 树仍为该 SHA；仓库 STATUS 所记 RC.3 发布 SHA 为 `1e2a045cc78bf40972181abb44e7117c56cf4401`，不同于审计树。没有在本次审计中编译上游、执行 CI 或 Lean 原型。以下是源码与规范核查，不是运行结果。

| 来源（相对于上游 SHA） | 现行事实 |
| --- | --- |
| `docs/adr/0068-single-current-public-contracts.md`、`docs/architecture/PROTOCOL_CONVERGENCE_POLICY.md` | 稳定版之前每个真实边界仅一套现行契约；拒绝旧格式，不探测版本、不兼容旧实现 |
| `spec/cli-tool.md`、`crates/cli/src/tool.rs` | 独立可执行 Tool；manifest 用 `schema: marqdo.cli-tool` + `requires.protocols` 声明实际能力；继承 `MARQDO_BIN`，无 `MARQDO_API_REVISION` |
| `spec/analysis.md`、`crates/cli/src/analysis.rs` | `check --emit PATH` 静态输出 `marqdo.analysis` rev 3；函数参数、语句/表达式、calls、imports、references、formula/code resources；`effects:["unknown"]` 不是纯度证明 |
| `spec/mapping.md`、`spec/markdown-profile.md` | `@exec`/`@knowledge` 是现有模式；知识区域、公式、表格、链接、代码块惰性；公式资源并非数学语义 AST；不得把原始 Markdown 正则解析为程序 |
| `spec/evaluation.md`、`spec/references.md` | Int 任意精度；`/` 返回 Float；`//` floor，`%` 随除数符号；运行预算；Markdown link 不等于 import/call |
| `spec/heading-annotations-v1.md` | Proposed，非当前能力；Prove 不依赖该提案或新增标记 |

目前 Analysis 未完整公开文档 AST、源码、模式、锚点及章节范围；两套引用解析可能不一致。此前的《marqdo-cli-public-analysis-issue.md》（统一公共静态分析边界，U01–U10）已经要求补齐这些内容，且明确单入口分析、不把知识库遍历加入 CLI、不增加 Document Protocol。Prove 开发依赖该 Issue 完成后的唯一现行 Analysis；不能以本文的目标形状声称上游已经实现。

### 2.2 新增需求审查矩阵

| Prove 所需能力 | 现有/已要求的公共能力 | 是否新增 CLI Issue |
| --- | --- | --- |
| 选定知识 H2 与直接 H3 | 已有 Issue §4–5：document、parent、effective mode、heading/range | 否 |
| 提取完整 display math 与原文位置 | 已有 formula/math AST；Issue §4/6：source、literal、payload/span/digest | 否 |
| 精确解析跨文档依赖 | Issue §5/7：anchors、reference states、context；未加载目标由 Tool 显式加载 | 否 |
| 获取绑定后的函数模型 | 现有 Analysis functions/signature/body；Issue §6/8 补全 stmt/expr shape 与校验 | 否 |
| 保证上下文、源码、依赖身份 | Issue §4/5/8：snapshot、entry、lock、source digest、ID 单射 | 否 |
| 获取数学语义 AST、解析 LaTeX | Prove 的领域职责，不属于 Markdown parser 或 Runtime | 否 |
| 定理导入、Lean 证明、证书、公理检查 | Prove 的领域职责 | 否 |
| 精确链接后的多入口遍历 | Tool 的依赖发现职责；无须 core corpus 扫描 | 否 |
| 任意运行时性质、执行证明 | 首版不承诺，不能以此扩大 CLI | 否 |

**裁决：目前没有已确认的新增 CLI 需求，不再编写上游 Issue。** 如果真实集成发现已承诺的公共字段缺失或错误，归入原 Issue 的实现缺陷；只有发现多个独立 Tool 共同需要且原 Issue 未覆盖的语言事实，才另开小范围 Issue，附最小复现和真实消费者证据。不得预先加入 proof annotation、math expression parser、theorem builtin、proof provider 或 `marqdo prove` 核心命令。

### 2.3 接入规则

`tool.json`（当前清单）：

```json
{
  "schema": "marqdo.cli-tool",
  "name": "marqdo.prove",
  "version": "3.1.1-beta.1",
  "command": "prove",
  "entrypoint": "bin/marqdo-prove",
  "requires": {
    "protocols": {
      "marqdo.analysis": {
        "features": [
          "marqdo.analysis.document_ast",
          "marqdo.analysis.function_signature"
        ]
      }
    }
  }
}
```

安装：`marqdo tool install PATH`；分发的 `PATH` 包含清单、可执行文件及固定验证后端。通过 `MARQDO_BIN`（绝对路径）启动 `check ENTRY --emit TEMP`，不经 shell；检查退出码和文件大小，严格验证唯一现行 schema、profile、所有相关字段、source digest、owner/span、身份和上下文。实际字段名以原 Issue 合并后的现行 spec/schema 为准，Prove 在一次集成中替换类型和 fixtures；不得保留兼容旧 revision 3 shape 的 reader。缺少新必需字段、出现已退役版本成员或未识别的关键扩展即报 `upstream.contract`，提示用当前 CLI 重新生成并重装 Tool。没有 Observation 依赖；不调用 `run` / `call` 进行证明。仅测试环境可调用真实 CLI 做语义对照。

## 3. 原生文档约定：唯一目标、唯一链接入口

### 3.1 规范化的最小单元

一个 proof unit 是一个 **有效模式为 Knowledge 的 H2**。该 H2 的直接子标题 H3 中必须恰好有一个规范名称为 `证明依赖` 的标题，有效模式同样为 Knowledge。该标题是 Prove 的明确选择标记和依赖声明，不是新的语言关键字。没有该标题的章节仅是普通知识，即便存在公式；Prove 不默认尝试证明所有文档。首版只使用这一名称，不同时维护 `Proof`/`Theorem`/`证明` 等别名，也不依赖机器翻译标题。

命题必须是 H2 的**直接正文中恰好一个独立的 display math block**（单独成段的 `$$` 多行块，由公共 AST 的 math_block 识别）。不使用 inline math、表格中数学、代码块中伪公式、引用块中的公式、H3+ 中的公式、最后一个公式或最长公式来选择命题。行内数学及普通正文可解释目标，但不提供逻辑前提。多个目标公式拆为多个 H2；需要多个结论时可用逻辑合取。没有目标或多个目标均报 `document.goal_count`，不能选一个继续。

`证明依赖` 是 H2 的直接 H3 且不能包含下级标题。其正文为空（基础命题，无文档依赖），或者恰好一个无序列表，每一项恰好一个普通 Markdown link（链接周围允许空白，无嵌套、无额外文本、无引用图片）。有其他节点/多条链接/重复链接报 `document.dependencies_shape`。解释性段落放在目标 H2 的正文或另一个 Knowledge H3 中。无需 `@prove`、YAML、表格、证书 ID 或 Lean 代码。

普通 Markdown 链接（包括证明依赖章节以外的链接）只用于导航；数学公式不会改变 Runtime 的解释，标题只是 Tool 自己的约定。即使文档没有 Prove，CLI 的渲染和计算仍不变。任意 fenced Lean/代码资源均不执行，不作为证明输入。首版不支持把任意自然语言证明步骤编译成逻辑指令；作者可以写解释供人/AI 阅读，它不获得核验状态。

### 3.2 最小可读实例（基础知识库）

`algebra.mq.md`：

```markdown
# 基础代数

## @knowledge 整数平方非负性

任意整数的平方均非负。

$$
\forall x\in\mathbb{Z},\quad x^2\geq 0
$$

### 证明依赖

## @knowledge 非负整数加法

两个非负整数相加仍然非负。

$$
\forall a,b\in\mathbb{Z},\quad (a\geq0\land b\geq0)\Rightarrow a+b\geq0
$$

### 证明依赖
```

`vector.mq.md`：

```markdown
# 向量数学

## @knowledge 平方和非负性

任意两个整数的平方和均非负。

$$
\forall x,y\in\mathbb{Z},\quad x^2+y^2\geq0
$$

### 证明依赖

- [整数平方非负性](algebra.mq.md#整数平方非负性)
- [非负整数加法](algebra.mq.md#非负整数加法)
```

预期：Prove 从入口读取 vector 的 Analysis，发现未加载的本地文档依赖，在允许范围内静态读取 algebra 的 Analysis，精确解析 anchor，先核验两个基础命题，继而尝试将加法定理实例化为 `a=x^2,b=y^2` 并应用两个平方定理实例。必须由 Lean 确认结论。两个链接可在其他文档中反复使用，不要求复制源证明。空依赖章节不会将定理变为公理。

这两个例子必须成为 release E2E fixtures。文档中的命题必须显式包含 `\forall` 与 `\mathbb{Z}`，即使叙述已经写了“任意整数”。这是一处必要的可读性与无歧义性取舍；数学上同样自然。例子是期望行为，不代表已被当前工具核验。

### 3.3 有条件的命题

```markdown
## @knowledge 正整数乘积为正

两个正整数的乘积为正。

$$
\forall a,b\in\mathbb{Z},\quad (a>0\land b>0)\Rightarrow a\cdot b>0
$$

### 证明依赖
```

定理是全称蕴含；只有具体实例满足前提时才能推出正积。Prove 不把 `a>0` 推断成所有整数的固有性质。报告必须保留整个前件。若前提矛盾，逻辑上蕴含可能成立，但不能据此声称存在满足前提的输入。首版不承诺一般可满足性判定；明确标记前提非空性未核验，并对常见直接矛盾给出诊断。不得因为搜索到证明就省略前提。知识依赖的条件同样由 Lean 校验，不做字符串替换式推理。

## 4. 数学语义编译：只支持能准确解释的公式

### 4.1 有限但明确的范围

数学输入不是任意 LaTeX。首版只支持任意精度整数 `\mathbb{Z}`，显式全称量词（一个可选的外层 binder），封闭命题、整数字面量、变量、括号、加减乘、有限自然数常量指数、比较、相等、不等、否定、合取、析取和蕴含。数学命题的类型为 Lean `Prop`，不是字符串或 Marqdo Bool。没有自由变量、隐式类型、隐式乘法、任意数学宏、隐式 coercion、实数、有理数、复数、矩阵、积分、求和、集合论、存在量词、递归数学定义或用户自定义符号。后续按真实需求扩展，不提前构建类型类系统。

这是目标语义子集，并非新的 Marqdo 语法；未支持的公式仍可正常作为 Markdown 知识显示。首版不使用 AI 形式化：用户可以用任意 AI 帮助改写公式/补充链接，但正式输入必须是可解析的源公式；改写要成为新的可审查文档内容。禁止用 LLM 猜定义域、生成候选 Lean 后自动将原文标为证明通过。

### 4.2 精确 grammar（首版固定，语义不依赖 TeX 引擎）

下面使用 EBNF 说明接受的数学记号，literal 中的 `\` 为一个反斜杠；这不是新增作者文件。忽略 ASCII 空白、换行及固定排版命令 `\,`、`\;`、`\quad`、`\qquad`（token 边界保留，不拼接标识符）；不解释其他宏。

```ebnf
Goal        = [ "\forall" IdList "\in" "\mathbb{Z}" "," ] Imp ;
IdList      = Id { "," Id } ;
Imp         = Or [ "\Rightarrow" Imp ] ;
Or          = And { "\lor" And } ;
And         = Not { "\land" Not } ;
Not         = "\neg" Not | AtomProp ;
AtomProp    = "(" Imp ")" | Compare ;
Compare     = Sum Rel Sum ;
Rel         = "=" | "\neq" | "<" | ">" | "\leq" | "\geq" ;
Sum         = Product { ("+" | "-") Product } ;
Product     = Signed { ("\cdot" | "\times") Signed } ;
Signed      = "-" Signed | Power ;
Power       = AtomInt [ "^" (Digit | "{" Nat "}") ] ;
AtomInt     = Nat | Id | "(" Sum ")" | ModelCall ;
ModelCall   = "\operatorname{" Id "}" "(" [ Sum { "," Sum } ] ")" ;
Id          = ASCII-letter { ASCII-letter | ASCII-digit | "_" } ;
Nat         = Digit { Digit } ;
```

- `Digit` 为 0–9；无小数、科学记数、十六进制。整数规范化为十进制 arbitrary precision；指数是 0–16 的自然数常量（包括 braced 10–16）；指数超限 `unsupported`，不截断。`x^12` 不合法；写作 `x^{12}`。变量不得重复，禁止保留/非法 identifier。`a b`、`2x` 不合法，写作 `a\cdot b`、`2\cdot x`。
- 左结合：`+ -`、乘法、合取、析取；右结合：蕴含与前缀否定/负号；指数绑定强于一元负号；`-x^2` 为 `-(x^2)`。比较不允许链式；`0<x<1` 必须写 `0<x\land x<1`。`\neg` 作用于命题而非整数；`\neg (x=0)` 合法。整数括号/命题括号使用类型化递归解析或有界回溯；全输入消费，不能容忍尾部 token。
- 无量词时只能形成封闭命题（可含已绑定模型函数及常数参数）。所有 `Id` 变量必须由显式 binder 唯一引入，禁止从解释、链接文字、知识库标签、Lean 隐式参数获得绑定。模型调用见 §7，其名字不是变量，禁止冲突。
- 公式的上游 AST 提供 literal 与源码 span；不得从 raw Markdown 重新扫描 `$`。记录公式 payload digest，原文和公式中的诊断位置按 UTF-8 half-open span；若 payload 与 raw 源不一一对应，至少可靠报告所属公式范围，绝不伪造更细位置。
- 一次词法与语法解析产生小型 `Goal/IntExpr/PropExpr` typed AST；所有已绑定变量转换为索引/内部唯一名，避免 capture 和 Lean 关键字注入；常量生成受控 decimal，函数通过精确 ID 映射。Lean 目标由节点构造或安全固定模板生成，不把原始 LaTeX 或正文拼接成 Lean 源码。
- Lean 中整数幂指数为 Nat；比较和逻辑连接明确映射为 `Int` / `Prop`；不得使用 Lean 的自动隐式变量或 `sorry` 补全。Lean 期望目标在证明搜索前单独 elaboration 并冻结；核验时使用相同 trusted frontend 重新生成目标，禁止由搜索器或证书自行提供权威目标。

示例：`\forall x\in\mathbb{Z}, x^2\geq0` 对应 `(∀ x : Int, x ^ (2 : Nat) ≥ 0)`。实际生成符号可使用 ASCII 或 Lean API，不要求与示例排版相同。

### 4.3 不要假装自动形式化完成

| 输入 | 预期 |
| --- | --- |
| `\forall x\in\mathbb{Z}, x^2\geq0` | 明确、可进入证明搜索 |
| `x^2\geq0` | `invalid`：自由变量，无明确域 |
| `\forall x\in\mathbb{R}, x^2\geq0` | `unsupported`：首版未支持实数域 |
| `A^2=I` | 未绑定符号/未支持数学语义；不猜矩阵 |
| `\forall x\in\mathbb{Z}, 2x\geq0` | 不支持隐式乘法；不自行修改 |
| `\forall x\in\mathbb{Z}, x^2<0` | 语法有效；搜索失败不自动等于反证；可核验反例时才 refuted |
| 正文“物理测量总是准确”但没有目标 | 普通知识，不证明 |

## 5. 证明链接与真正的知识复用

### 5.1 两种引用对象，一种链接语法

证明依赖列表的链接只能有两类有效目标：

1. 满足 §3 的 Knowledge H2：可核验的定理依赖（递归检查）。链接文字仅供阅读，正式身份取上游 canonical UnitId；不能通过名称相似度选定定理。
2. 真正定义函数的 Exec H2：明确的程序模型对象（§7）。只有在模型调用使用它时才编译；不是已证明定理，不能作为命题假设。

链接必须含非空 fragment；首版仅支持同文档 `#anchor`、允许本地根内的相对 `.mq.md` 链接，包含 percent encoding 时按上游现行规则解码一次。使用公共 anchor/UnitId 与已声明精确 fallback；歧义报错。不能把任意 H3、整文件、普通未选择 H2、外部网页、远程 git URL、file URL、未知资源、图片或 `.lean` 当作定理。禁止网络下载和隐式导入。未加载目标不是缺失：在允许范围内由 Prove 把它作为新的静态入口调用同一 CLI，复用快照；不增加第二套 Markdown parser/anchor 生成算法。

默认范围为入口的 Marqdo 项目根（有 manifest 时）或入口所在目录（无 manifest）；工具可用一个显式 `--root DIR` 设置受控本地文档根，包含入口。根是读取授权范围，不覆盖 CLI 的包/模块解析规则。只有指向根内真实文件才可由 Tool 新加载；路径 canonicalize 后检查根边界，拒绝符号链接逃逸、路径控制字符、特殊文件、非法百分号编码、不可读目标；复查读取前后身份/摘要，限制文件数和总字节。CLI 已加载的依赖包源码由 Analysis 提供，在它们实际公开的包身份及锁定上下文中解析同一 catalog；不利用包缓存的物理路径猜测其他文件。首版不承诺自动发现远程/未加载的外部包；跨项目复用必须在显式根下提供真实本地文档或已有合法 loaded module snapshot。不会访问整个文件系统来查找知识。

### 5.2 身份与上下文

每个 proof unit 保留：入口/项目/包上下文、ModuleId、UnitId、canonical source digest、Analysis exact digest、目标 math span/digest。不要拆分展示 ID 字符串推断父级。内部工作区用 canonical local file identity + verified package context 绑定；跨入口相同文档的 `workspace_snapshot` root_id 可能不同，因此不能简单按 root_id 或 basename 去重。仅在同一受控根、同一物理文件/包实例、相同原文字节及相关语义上下文相容时合并；若两入口给出不一致的函数绑定或源摘要，报 `link.context_conflict`。绝对机器路径仅可作本地读取/诊断，不写入可移植证书。不同文档中的同名标题是不同证明单元。

声明的链接构成精确的 DAG。使用 DFS（三色）或拓扑排序；检测自引用和循环，给出具体引用链。有限预算防止极深链、重复解析和拒绝服务。数学归纳不是文件循环：首版不通过文件相互依赖实现归纳。独立目标的失败不会阻止其他无依赖的目标被检查，但整体批次返回非成功状态。依赖未核验则 `blocked`，不得作为公理或把依赖的 `unknown` 当作目标已反驳。

### 5.3 复用的是 Lean 定理，而非文本或“证明成功”标记

证明单元生成内部唯一 Lean 声明名（由无歧义结构化来源键和目标 digest 编码或 SHA 派生；不得仅由中文标题转写）。每项声明表示原始全称命题；在后续目标环境中导入经核验的实际定理对象。Lean 负责全称实例化、类型约束、前件推导和逻辑组合。无需自己实现一阶合一器、逻辑搜索引擎或数学知识图谱。

例如 `vector` 的目标可内部生成类似如下证明项（只用于说明后端，不是作者输入）：

```lean
fun x y => add_nonnegative (x ^ 2) (y ^ 2)
  ⟨square_nonnegative x, square_nonnegative y⟩
```

实际 Lean 名称由生成器确定；上述代码仅说明参数实例化与前件合取。不同域/类型/定义的定理不能因为中文名称相同而通用。

每项证明至少区分 `declared_dependencies`（允许使用的文档依赖）、`used_dependencies`（证明项与类型的实际直接 Marqdo 定理/定义依赖）、`transitive_dependencies`（实际传递闭包）。记录固定基础库的版本/公理闭包；用户不需要声明 Mathlib 的每一个底层引理。未使用的候选显示出来，不能宣称所有链接均参与了推导。只允许来自声明依赖及其已核验闭包的项目定理/模型定义；禁止通过环境中偶然存在的无关项目定理证明目标。实际依赖由 Lean elaborated term / environment 构造获得，不通过扫描生成的 Lean 文本或 tactic 日志猜测。传递引用一个定理不等同于拥有其内部所有逻辑前提；Lean 检查类型与实例化。

### 5.4 搜索策略：优先真正使用链接，后端已有能力优先

顺序固定且受预算约束：首先引入全称变量、拆解明确前提；以声明的已验证定理与局部假设为候选，利用 Lean 自带 apply/构造逻辑/有界 `solve_by_elim` 等能力做实例化及组合；必要时使用固定的整数数学策略（如 omega、positivity、ring、nlinarith，具体可用名称在锁定工具链中测试）。无链接的基础命题使用同一核验路径的基础策略。可以在链接搜索失败后使用固定基础策略，但结果必须报告实际依赖，不能伪造链接贡献。搜索策略选择不是语义或协议版本选择。

必须有专门验收夹具使 `vector` 的组合优先实际使用两个文档定理（在链接阶段不得以 Mathlib 的 `positivity` 等独立证明绕过）。可通过测试受控 link-only 搜索阶段及 kernel term 的依赖闭包来验证；不要求所有真实知识的链接必然被使用。禁止把 `have _ := ...` 这种与结论无关的死步骤当作真实组合证据；组合夹具需核验项确实将两个依赖的结论用于目标，而不是简单出现名称。导入命题应使用 opaque theorem，不展开放大其已核验的证明体进行重复搜索。

搜索超时/资源不足为 `unknown`，不允许降级为无核验证明。第一版无需 LLM 辅助证明策略，也不需要开发通用自动定理证明器。

## 6. Lean 后端与可信核验：一个后端、一条验收路径

### 6.1 角色及最小可信基础

Rust 负责读取 Analysis、提取目标、解析受限数学语法、精确链接、资源管理和制品绑定。Lean 负责 elaboration、定理应用、数学推导和 kernel 检查。不得以 Rust 布尔计算的真值代替 Lean 证明；不得内置第二套逻辑内核。固定工具链与 Mathlib 的精确版本/commit、传递依赖 lock 和验证后端摘要；不使用浮动 `latest`，不运行时自动下载依赖。M0 选择已能真实运行的匹配版本并提交 `lean-toolchain` / `lake-manifest.json` 等**工具自身**构建文件（不是知识作者需要的文件）。第一版只支持该固定环境。Lean 是 Prove 的真实依赖，不是 CLI 或 Knowledge 的依赖。

Lean 的 kernel 可以核验形式化命题，但不会自动保证公式转换、源码绑定或程序模型与作者原意一致。可信计算基础包括：真实 CLI 及其静态语义、Prove 的目标编译/链接与模型映射、固定 Lean/Mathlib 逻辑和受信验证组件、OS 隔离边界。须对这一基础诚实披露。证明搜索策略只产生候选 proof term，不决定正确性。数学公式与解释性自然语言可能冲突，报告只对公式负责。

### 6.2 固定流程

```text
原始 .mq.md
  ↓ 真实 CLI（静态 Analysis）
明确目标 + 精确引用 → 递归加载/拓扑排序
  ↓ 受限公式编译 / 可选纯函数模型映射
冻结 Expected Proposition 及其定义环境
  ↓ Lean 有界搜索（候选证明）
可核验 proof term + 实际引用闭包
  ↓ 独立 verifier（重新构造 expected，核对定义、kernel、公理）
已核验定理 → 缓存 → 后续文档链接
```

一次证明任务只有一个目标编译器。验证器可以重新调用同一个确定性目标编译器以构造期望命题，但不得接受搜索器提供的目标作为权威，也不要为核验再实现一套公式解析器。搜索器不能修改受信目标及基础环境。每个依赖先完成独立核验，作为真实定理进入后续环境。批量处理可以复用经过验证的基础环境和本地缓存，不必每个命题启动全套 Mathlib 构建。

### 6.3 证明重放的技术落地

采用 Lean 已有的 proof export / kernel replay 能力，避免自研任意 Lean AST 序列化和新的证明内核。参考 Lean 官方 [Validating a Lean Proof](https://lean-lang.org/doc/reference/latest/ValidatingProofs/) 及 [Axioms](https://lean-lang.org/doc/reference/latest/Axioms/)。官方区分可信环境的 `lean4checker --fresh` 和面对潜在恶意证明的 `comparator` 隔离导出、独立校验路径；直接读取来源不可信的 `.olean` 并不安全。

M0 必须实测选定 Lean 版本的导出/重放能力：用固定工具链现有的 `lake comparator` 或其配套的 proof export、受验证输入的重放组件建立集成，明确实际命令、导出形状和调用方式，写入唯一实现规范。本文不假定某个尚未验证的命令行参数或稳定 API。**正式 replay 必须消费已产生的证明项（含必要声明），不是重新运行原 tactic 搜索。** 如果选定工具链无法独立导出并安全重放，先解决该后端集成阻塞；不得把重新编译含 tactic 的 `.lean` 当成独立重放，也不得把任意 `.olean` 直接导入信任域作为替代路径。允许本地由可信进程生成的 `.olean` 用于性能缓存与 CI 的 `lean4checker --fresh` 附加验证，但不构成对外部证书的第二条验收路径。

Verifier 必须能够：

- 独立构造期望 Lean 命题、模型定义和已核验依赖身份；检查证明项实际类型与目标精确对应（允许定义等价及 alpha rename，不允许无关但可证明的替代目标）；比对传递定义的真实含义，不能仅比对名字或打印文本。
- 从可信基础环境及已核验依赖中构建检查上下文；对导出数据严格结构验证，拒绝截断、伪造、未声明引用、重复声明、未解决 metavariable、过量深度/大小或循环；不加载外部插件或执行任意 Lean 源码。
- 将实际 proof term 交给 Lean kernel 重放；检查命题及其实际依赖的公理闭包。只允许固定 Lean 基础公理 `propext`、`Classical.choice`、`Quot.sound`，禁止 `sorryAx`、自定义 axioms、native evaluation 引入的公理（含相应 `_native` / `Lean.trustCompiler` 等），不得把允许公理写成通配符。即使 proof search exit=0 也要检查。
- 只从核验结果输出 `verified` / `refuted`。如果无法独立检查目标、证明项、依赖闭包或环境，就没有 verified 状态。比较器内部用于表示 challenge 的占位证明不允许成为最终依赖或用户定理。

选择这一较严格的安全路径是因为未来文档和制品可能来自 AI 或第三方。复用官方工具链的能力，而不是在 Prove 中重新设计一个 proof language 或实现 Lean kernel。第一版无需跨 Lean 版本重放，也不要求运行多个不同的 proof assistant；额外独立 kernel 可作为 CI 防御增强而不是第二种语义或用户接口。

### 6.4 搜索、执行与安全

文档/链接/缓存/证书一律不可信数据。用户不得提供任意 Lean import、tactic、宏、`#eval`、`run_cmd` 或编译脚本；模板或 Lean API 只接受内部 typed AST 生成的受控表达式。CLI 的 Tool 在调用用户 OS 权限下运行，不自动继承 Marqdo Runtime 的沙箱。Prove 自己承担隔离：固定绝对 executable，argv 调用，无 shell；私有临时工作区、最少环境变量（不传 API keys/SSH credentials）、只读固定依赖和输入、网络禁用、CPU/内存/磁盘/进程数/时间限制，结束时杀进程组与清理。禁止搜索进程写 verifier、源文档或缓存正式位置；仅在校验通过后由父进程发布制品。若平台缺少所声明的安全隔离，失败并给出诊断，不静默切换到无隔离运行。

默认 Linux x86_64（与当前 CLI 发布平台相符）。M0 证明隔离可在该平台真实使用；首版不宣传未经过完整门禁的平台支持。恶意文档不允许执行 fenced code，链接不允许访问网络；证明搜索与 proof replay 过程均应限制资源。静态 CLI 子进程也在受控读取范围和超时下使用，包解析只能使用已存在的、合法锁定的依赖；离线测试必须验证没有运行时下载或执行。所有 OS/配置失败单独报告，而非退回其他协议。

## 7. 可执行知识桥接：首版只支持一个有限模型

### 7.1 为什么保留这个小功能

如果 Prove 只是 Markdown 数学命题加 Lean，仍然与一般 literate mathematics 工具接近。首版保留一个非常小的程序桥接闭环，以验证 Marqdo 的独特性：同一份文档中的计算对象可以被数学知识精确引用，已核验数学定理可以帮助建立程序模型性质。不要将此扩展成完整的程序验证框架。

`arithmetic.mq.md`：

```markdown
# 整数计算

## @exec square

`params(x: Int)`

计算一个整数的平方。

`return x * x`

## @knowledge 平方函数的非负性

平方函数的返回值在精确整数计算模型下非负。

$$
\forall x\in\mathbb{Z},\quad \operatorname{square}(x)\geq0
$$

### 证明依赖

- [square](#square)
- [整数平方非负性](algebra.mq.md#整数平方非负性)
```

与 §3 同样的声明结构，无额外 `@exec` 契约表格。作者使用 `\operatorname{square}(x)` 明确区分函数调用与数学乘法，公式中的 `square` 由依赖列表中指向 Exec H2 的 `[square]` 绑定。链接文字在**仅此类程序对象链接**中是显式数学 alias，必须匹配 §4 的 ASCII Id，保持大小写、在当前目标内唯一，不得冲突；允许 `[f](arithmetic.mq.md#square)` 与 `\operatorname{f}(x)` 对应。数学定理链接文字不参与绑定。每个程序 alias 必须至少被目标使用一次，多余对象链接视为声明错误（不是可任意引入的公理）；未声明的函数报 `model.unbound_alias`。参数数目必须完全对应签名、位置按声明顺序，不支持缺省、命名参数或变长参数。

### 7.2 支持子集（完整而有限）

| 类别 | 支持 | 不支持 |
| --- | --- | --- |
| 参数 | Analysis explicit signature，全部 `Int`，无默认值，唯一参数名（含零参数） | inferred、未标注、Float、Bool 参数等 |
| 局部变量 | 单一函数帧；先定义后读取；局部 assign/rebind | Memory/index assign、全局状态、动态值 |
| 表达式 | Int literal、变量、整数一元负号、二元 `+ - *` | `/ // % **`、布尔运算、List/Record/Index/Member、任意 call、浮点数 |
| 函数体 | 零或多条局部赋值 + 恰好一个末尾 `return`，返回 Int | branch、loop、break/continue、提前 return、fallthrough Unit、expression stmt、递归、插件和任何调用 |
| 作用域 | 单个静态 FunctionId；跨文件可精确引用该函数 | 动态调用、跨包执行、函数值、隐式依赖推断 |

支持整个被选函数的 IR，不能跳过未支持语句。即使表达式中的未支持部分看起来不会运行，也必须拒绝映射。`effects:["unknown"]` 不是纯度证明；纯度来自对上述完整有限 AST 的白名单验证。数学层允许常量指数，程序层首版有意不支持 `**`（避免与运行预算、负指数异常混淆）。不要因此在 core 增加求值器、类型系统或额外数学运算。此边界可直接用当前 Analysis 表达，原上游 Issue 补足其结构校验即可。

### 7.3 唯一模型映射

以 Analysis 的 typed IR 为输入，检查参数域、每个变量定义及语句，建立符号绑定环境，将局部赋值转换为顺序 Lean `let`，最终 return 转换为 Lean Int 表达式。重新赋值创建新内部槽位，不能错误复用旧值。禁止用 raw Markdown 解析、正则或 LLM 推断函数语义，不运行函数来归纳通用性质。

示意（内部生成，不写入源文档）：

```lean
def model_square (x : Int) : Int := x * x
-- 期望目标：∀ x : Int, model_square x ≥ 0
```

上述目标通过展开明确的模型定义并实例化已核验的整数平方定理可核验。所有依赖的模型定义在搜索前固定并受 verifier 核对；证明器不得自行替换 `model_square` 为另一个实现。报告的 scope=`program_model`，statement 保留模型对应的原始 FunctionId、source/Analysis/IR digest 及支持语义说明。数学定理依赖若引用了程序模型，其传递 scope 不可降级为纯数学；保留全部模型身份。

程序模型的语义为精确整数、有限直线函数的数学计算，忽略运行时预算、宿主资源及实际解释器实现缺陷。因此证明**不是**整个 Marqdo 程序的总正确性或真实运行时的安全保证。对支持的 IR 建立清楚的结构映射规则与真实 CLI differential fixtures；测试是语义一致性工程证据，不等价于对 Rust 运行时的形式化 refinement theorem。首版不声明 `runtime_verified`。数学和程序模型均进入同一 Lean 核验流程，而非两个独立后端。

变异示例：将 `return x * x` 改为 `return x * x - 1`，旧证书立即 stale；对新模型，原目标为假（x=0 是反例），不得通过旧证明。若只实现有限反例检查，必须由 Lean 证实 `¬expected` 后才报告 refuted。将函数改为 `return x / 2`，应 `unsupported`，不能把 Float 除法建模成整数除法。

## 8. 证明制品与复用：少文件、可核验、可重建

### 8.1 项目外观

```text
research/
├── algebra.mq.md
├── vector.mq.md
├── arithmetic.mq.md
└── .marqdo/
    └── prove/
        └── <content-addressed generated proof bundles>
```

普通作者仅维护原始文档；无 `proof.yaml`、`contracts.json`、`theorems.json`、手写 `.lean`、独立图谱、SQLite 或向量索引。生成制品放在可删除的缓存目录，不参与普通文档的编写或 CLI 执行。工具自身的 Lean 项目/lock 属于工具发布件，不属于每个知识库。临时 Analysis/生成 Lean/中间编译文件在私有目录使用，非调试模式清理，不输出一组必须手工维护的中间文件。

### 8.2 一个证明包契约

选择一个生成的 bundle（目录，允许明确导出到 `--out`），包含唯一 `manifest.json` 与固定 Lean export proof payload（工具链现有格式；具体文件名和结构在 M0 固定）。不自造第二套 proof term 表示，不再创建多个各自独立的报告/依赖文件。一个包可包含一个或多个明确目标及其已验证传递闭包，物理实现可在本地按内容摘要共享，导出时必须自包含必要的项目证明和模型定义（固定基础库按版本校验，不打包整套 Mathlib）。JSON 输出报告是同一内部结果对象的投影，不是另一套证书。包由工具生成，作者不手工维护。

manifest 至少包含：唯一 schema identifier（建议 `marqdo.proof` revision 1）、目标及命题身份、scope、受控相对来源 locator/ModuleId/UnitId、所有参与 source/Analysis digest、目标 span/formula payload digest、模型定义 digest、declared/used/transitive dependencies、固定基础库与编译器/验证器/语义映射身份、公理闭包、proof payload 文件大小及 SHA-256。命题的形式化可读表示用于解释；核验权威为从当前文档重建的 Lean Prop 与 proof payload。规范化字段和摘要使用确定性序列化，分隔符无碰撞；绝不将缓存的 `verified:true`、文件名、校验和或签名当成数学证明。拒绝未知字段、旧格式、缺失/重复项、非法路径和摘要不符。缓存 root 仅 Tool 使用，输出采用独占临时路径+原子提交，失败不保留看似有效的部分结果。

实际 replay 要求当前源文档可取得（或已明确选择的源快照，首版默认只验证当前文档）。从当前入口按同一链接和 Analysis 流程重新提取目标及依赖，核对摘要，并使用 §6 的 verifier 直接重放保存的 proof term，不重新搜索。若缺少当前源、环境不一致、依赖失效、目标变更，则不能标记为当前证明。首版不实现无需源文档的跨版本离线签名证明协议；复用的前提是精确来源和固定形式化环境可获得。

### 8.3 保守增量规则

首版只做安全的内容寻址缓存，不实现细粒度语义等价分析：任一参与证明的原始源文档、Analysis exact bytes、公式目标、依赖 proof bundle、基础库或工具链身份改变，即使只是修改叙述，也使相关缓存 key 失效，需要重新核验或重新证明。保持未受影响的独立目标可复用。后续才考虑经证据验证的 semantic digest 优化；绝不能因“看起来只是文档修改”绕过源绑定。SHA-256 是完整性/身份辅助而非真实性保证。cache hit 仍执行可信重放；不能仅凭本机文件假定未被修改。

跨文档复用通过普通精确链接和递归证明加载完成，证书只是加速及可移植核验的产物；不存在专用定理注册表或全局数据库。第三方文档可重新编译或通过安全导出的 proof term 重放，不导入第三方任意 `.olean` 或执行任意 Lean。

## 9. 用户接口：只需要两个业务命令

建议作为通用 Tool 安装后的最终 CLI：

```sh
marqdo prove check vector.mq.md
marqdo prove check arithmetic.mq.md --unit '平方函数的非负性'
marqdo prove check vector.mq.md --out ./vector-proof --json
marqdo prove replay vector.mq.md ./vector-proof
```

- `check ENTRY`：默认入口文件中所有符合 §3 的 H2（不扫描整个目录）；递归处理明确依赖，自动尝试证明并核验，发布缓存；`--unit FRAGMENT` 使用入口文档的精确 anchor 规则（包括上游明确保留的唯一 canonical-name fallback，非模糊搜索），有歧义失败；`--root DIR` 显式允许本地引用范围；`--out PATH` 仅在至少一个请求目标且全部 verified 时导出一个包（refuted 的反证仍可在内部缓存保存，但不能作为可用定理导出）；`--json` 输出同一结果的机器格式。默认入口可为 `index.mq.md`，但示例均显式路径。`--unit` 不接受任意文件系统路径；拒绝超出 root。
- `replay ENTRY BUNDLE`：重建期望目标、确认 bundle 与当前来源及环境，再重放；不搜索、不自动证明、不联网；支持 `--root DIR`、`--json`，目标集由 bundle 与当前入口核对。对不同 bundle 版本、缺失依赖或 stale 给出具体重新 `check` 的提示。
- `--help` / `--version` 是常规 CLI 元信息，不是新增业务命令。不要增加 init/link/compile/emit/cache/serve 等子命令；内部流程不因用户选项产生多套协议。不支持 Legacy 命令或兼容开关。

报告中无目标时显示 `no_targets`、退出 0，不代表文档得到证明；指定 `--unit` 未找到目标时非零。已证明的目标只在自己范围及条件下成立。默认按原文顺序展示目标、依赖状态、具体位置；不要在源文档自动写入绿勾或修改数学命题。知识库无模型依赖。

## 10. 结果、诊断和边界

### 10.1 结果对象

结果包含 `outcome`、`scope`、`freshness`、`statement`（原公式及规范化目标）、`source`、`premises`（显示全量前件；非空性状态）、`declared_dependencies`、`used_dependencies`、`axioms`、`diagnostics`、`certificate`（成功才有对应引用）。首版不支持外部领域公理；有条件命题通过证明完整蕴含式得到 verified，不将它另外标记为无条件事实；不得将解释性正文列为已验证前提。`scope=mathematical|program_model`，无 `runtime`。`freshness=current|stale|unavailable` 独立于逻辑结果。

| outcome | 定义 |
| --- | --- |
| `verified` | 期望命题（含量词/前提）已由独立 verifier 重放，源及环境绑定当前 |
| `refuted` | 同一 verifier 核验 `¬expected` 的证明；例如一个可验证具体反例推出全称命题否定 |
| `unknown` | 搜索耗尽、超时或策略无法决定；不是反驳 |
| `unsupported` | 公式/类型/程序构造超出明确承诺的范围 |
| `invalid` | 文档约定、输入、目标、链接或证明制品不合法 |
| `blocked` | 必需声明依赖未完成核验；不得借用其结论 |
| `error` | CLI/Lean/隔离/IO/环境等工程故障，不是逻辑结论 |

`refuted` 的最小实现：对于受支持全称整数命题，用有限、有界的反例候选集（建议按 0, ±1, ±2 等顺序，变量数/组合有预算）寻找候选，再生成由 Lean kernel 可核验的原命题否定证明；仅当实际否定 proof term 通过同一 verifier 才返回 refuted。闭合命题可直接尝试反证。不承诺找出所有反例。搜索器内部的具体计算、Rust test 或失败日志不是反例证书。

常用稳定诊断 code：`document.goal_count`、`document.dependencies_shape`、`formula.free_variable`、`formula.unsupported`、`formula.syntax`、`link.missing`、`link.ambiguous`、`link.cycle`、`link.outside_root`、`link.context_conflict`、`model.unsupported`、`model.unbound_alias`、`proof.budget`、`proof.untrusted_axiom`、`proof.target_mismatch`、`certificate.stale`、`certificate.invalid`、`upstream.contract`、`backend.unavailable`、`backend.isolation`。附 owner/span、简明原因和纠正动作，不将 Lean 巨量堆栈直接作为用户界面。debug 可保留内部信息但不可泄漏 secrets。

退出码目标：0=所有请求目标 verified 或无目标；1=至少一目标未 verified（含 refuted、unknown、unsupported、invalid、blocked、stale）；2=工程故障、命令行错误、上游契约/后端不可用。批量以 2 优先于 1。机器 JSON stdout 只有一条完整对象；stderr 为诊断/进度；错误也应有一致结果或明确进程失败，不通过字符串“success”猜状态。

### 10.2 证明不是万能的：明确停止条件

| 场景 | 首版结论/处理 |
| --- | --- |
| 数学公式完整且证明搜索成功 | 只核验实际公式 |
| 命题成立，但当前搜索策略不够强 | unknown，作者可补充有效定理链接或改写为更小的明确目标 |
| 实数、复数、矩阵、概率、量子态 | 正常知识文档，证明选择时 unsupported；不能用整数假装 |
| 循环、递归、浮点、Memory、外部调用 | 相关程序模型 unsupported，不影响其他纯数学知识单元（前提为入口 CLI 静态检查成功） |
| API、插件、物理设备的行为 | 不自动假设、不证明现实事实 |
| 自然语言经验、文献结论、实验测量 | 不是当前形式化对象；知识有效性需其他证据 |
| 文档写错公式但 Lean 证明成功 | 仅证明写出的公式，不能为作者本意担保 |

一般自动证明与程序终止性不存在可覆盖所有输入的万能决策程序。首版不增加前置条件表格、循环不变量、异常模型、概率语义、浮点误差证明、通用函数组合验证等模块。后续只在具体科研例子及独立验收标准支持时扩展。发布不等于宣布“所有知识可证明”。

## 11. 代码架构与职责：小模块、单向依赖

建议采用单 Rust package + 一个内部 Lean 后端项目。目录可在实现时适当合并，但不得为了规模看起来完整而生成空壳模块。

```text
marqdo-prove/
├── Cargo.toml
├── Cargo.lock
├── README.md
├── tool.json
├── src/
│   ├── main.rs           # 参数、退出码、展示；不包含数学推理
│   ├── lib.rs            # 公开少量内部工作流入口和类型
│   ├── analysis.rs       # 真实 CLI invocation、公共 DTO、快照校验
│   ├── document.rs       # 从公共 AST 提取目标与依赖链接
│   ├── formula.rs        # 受限数学 lexer/parser/type/scope；必要时拆小文件
│   ├── linker.rs         # 受控多入口 catalog、精确引用、DAG
│   ├── model.rs          # 纯整数函数子集检查与 Lean 模型映射
│   ├── lean.rs           # 固定后端调用、goal 编译、搜索/重放、资源管理
│   ├── certificate.rs    # 单一 bundle 契约、身份、缓存和发布
│   └── prove.rs          # 唯一 orchestration：check / replay
├── lean/
│   ├── lean-toolchain
│   ├── lakefile.toml      # 或工具链要求的唯一构建描述
│   ├── lake-manifest.json
│   └── MarqdoProof/      # 固定基础环境、typed generation/search/check glue
├── docs/
│   ├── DEVELOPMENT.md    # 本规范（合并后维护一份当前设计）
│   ├── STATUS.md         # 已执行证据，不把计划写成结果
│   └── evidence/         # 发布候选 SHA 与真实测试记录
├── examples/             # 仅源 .mq.md；可读的正例与说明
└── tests/                # parser、linker、kernel、real CLI、security、release
```

| 模块 | 必须拥有的责任 | 禁止拥有的责任 |
| --- | --- | --- |
| analysis | CLI public schema 校验，原始来源快照 | 私有 Rust IR crate 依赖、重建 Marqdo parser |
| document | proof unit 选择、目标/链接 span | 数学推断、搜索、执行 Lean |
| formula | 小型 typed mathematical AST、明确定义域与作用域 | 任意 LaTeX 渲染、自然语言理解、Lean 类型类系统 |
| linker | 精确目标 ID、依赖闭包、循环/冲突检测 | 向量检索、符号猜测、逻辑推理、执行用户函数 |
| model | 受支持 IR 子集与确定性映射 | 自建 Runtime、符号执行通用算法、伪造纯度 |
| lean | 目标生成、受控后端、证明项与 verifier | 将任意用户文本直接拼为 tactic 或脚本 |
| certificate | 单一制品、source/goal/environment/proof binding | 以缓存命中代替 kernel 验证、历史迁移 |
| prove | 按拓扑顺序组织工作流、汇总结果 | 重复各层解析或实现第二条验证路径 |
| main | CLI flags/输出 | 业务逻辑与领域分支堆积 |

推荐单向数据流：`analysis -> document -> linker -> formula/model -> lean -> certificate`，由 `prove` 调用这些组件（提取/解析可并行，但正式结果必须确定性排序）。`formula` 是小型独立数学解析层；`model` 消费 Analysis typed body；两者不依赖 CLI argument parser 或文件写入。证书层只处理核验过的结果和重放数据，不可自行设置成功标志。`lean` 可以内部拆成 `search`/`verify`，但两者必须消费同一 goal schema、同一基础环境和同一输出校验约定。禁止循环 crate 依赖、按版本拆多套业务路径、为每个 struct 创造 factory/adapter/manager trait。

### 11.1 实现纪律

- 复用 Rust 的基础库及成熟 crates；锁定依赖；不从外部 Tool 私有仓库引用源码。对 JSON、proof payload、LaTeX、路径等不可信输入使用类型化 `Result`，禁止未经验证的索引、panic、`unwrap`。
- 分离原始 identity、locator、source span、digest 与 Lean 内部 symbol，不能混为一个字符串。公共协议字段只来自现行 schema；未知 required 字段不能 `default` 掉。
- 新增每个依赖必须有具体需求，优先 Mathlib/Lean 已有能力。Rust 无需实现通用一阶逻辑、SAT/SMT、自制数学库；不新建网络接口或 AI service。
- 证明代码由可信 generator 产生，独立 verifier 重新绑定；所有用户可编辑内容只有 Markdown 及公式，没有用户 tactic 执行通道。禁用无约束的模板插值和 `autoImplicit`。
- 清晰的中文/英文诊断说明和小型例子优先于大量复杂配置；例子必须作为真实测试运行。README 明确首版支持/不支持，不可把规划当能力。
- 正式接口发生变化时，在同一次集成中更新生产者、validator、fixtures、消费者、文档及 CI；删除旧 reader、writer 和协商路径。可删除缓存重建，无数据库/证书迁移器。Git history 保留历史，而当前分支只留唯一目标架构。

## 12. 开发顺序：同一架构的交付里程碑

| 阶段 | 实现工作 | 不可跳过的完成证据 |
| --- | --- | --- |
| M0：可行性验证 | 锁定上游真实 Analysis；确定公式 AST、最小语法与准确 source span；确定可用 Lean+Mathlib+export/replay 后端及隔离；固定实际 payload shape、limits | 真实 CLI 读取示例；Lean 可证明简单命题并独立重放；假目标、sorry、伪造 proof 被拒；离线隔离成功。若官方导出/重放不可落地，停止扩张并解决此阻塞 |
| M1：原生数学知识 | `analysis/document/formula`；单目标提取、全称变量、整数算术和逻辑；基础搜索、核验及报告 | 从 `.mq.md` 到 verified / refuted / unknown / unsupported 的真实闭环，非法目标不得送入搜索；不能先放宽可信条件后补 |
| M2：知识链接和组合 | 多入口精确 catalog、递归 DAG、内部命名、定理加载与 Lean 组合；当前缓存/证书 | algebra→vector→第三文档真实组合；actual proof dependencies 包含指定定理；断链/循环/条件不满足拒绝；不需要手写 Lean |
| M3：有限程序桥接 | 白名单 Analysis IR、顺序赋值模型、数学 alias、数学定理复用 | arithmetic 示例及变异反证；模型输出与真实 CLI 对照；所有 unsupported 构造拒绝；scope 不伪称 runtime |
| M4：独立发布闭环 | 完整 replay、导出/缓存、负例、预算、安全、工具安装、文档/性能、独立发布证据 | 干净 Linux 环境冷安装，真实 `marqdo prove check/replay`，无 Knowledge/View/LLM/联网；验收矩阵全部通过 |

M0–M4 是同一目标设计的开发阶段，不是五个要兼容的协议。不得以“当前只完成 M1”声称完整 Prove 已交付。M0 原型的后端 API/工具链选择是有意留给真实工程验证的实现决策，不允许降低后续验收门槛来绕过问题。

## 13. 完整验收矩阵

以下编号必须对应自动化测试及真实命令输出。测试不得依靠模拟 Analysis 代替真实 CLI 全链路；非法输入和篡改制品可以由真实产物变异产生。单元测试不替代安装包测试。逻辑结果/依赖/范围/状态要求是硬门禁。

| ID | 测试 | 预期 |
| --- | --- | --- |
| D01 | 普通 Knowledge H2 有公式、无 `证明依赖` | no target，不启动证明 |
| D02 | §3 algebra 与 vector 原文 | 正确提取 3 个唯一目标，保留 Unicode span |
| D03 | Exec H2 中表格/公式/同名标题、代码块中的伪章节 | 不作为 proof unit；不执行资源 |
| D04 | H2 直接正文 0/2 个 display math、H3 中额外公式 | 前两者 invalid；H3 公式不改变目标 |
| D05 | 普通列表/链接/图片/嵌套标题伪装成依赖列表 | 非法形状拒绝；普通导航不作为依赖 |
| D06 | BOM、CRLF、中英文、emoji、无末尾换行 | 原文摘要及 span 正确，无越界、无乱码 |
| D07 | 同一文档包含有效目标和不支持目标 | 独立目标核验不受后者影响，批次非零 |
| D08 | CLI 静态检查失败 | 不从 raw Markdown 绕过；报明确上游错误 |
| F01 | 全称整数、封闭命题、极大整数 | Lean 类型准确，不转 float |
| F02 | `-x^2`、`(-x)^2`、`x^{12}`、结合性 | 分别与预期 Lean term 对照 |
| F03 | 多变量、嵌套合取/析取/否定/蕴含 | 量词作用域与逻辑优先级正确 |
| F04 | 未绑定/重复变量、未知命令、尾部 token、隐式乘法 | 拒绝，不猜测或忽略尾部 |
| F05 | `\mathbb{R}`、矩阵、求和、分数、存在量词 | unsupported，保留原文 |
| F06 | 链式比较、超限指数、非法标识符、深层嵌套 | 明确诊断，预算受限 |
| F07 | 正数乘积、蕴含前提 | 证明的是完整条件命题；报告不删除前提 |
| F08 | 矛盾前提 | 可核验蕴含但显式提示空真风险；非空性未证明 |
| L01 | 同文档/跨文件、中文锚点、percent encoding | 精确定位目标，无二次解码 |
| L02 | 同名标题、slug 冲突、路径同名 | 尊重精确 anchor；歧义失败，不选第一个 |
| L03 | 依赖未在 Analysis 模块闭包但真实存在 | 工具静态加载新入口，不改 program imports |
| L04 | 不存在文件/fragment、非 proof H2、外部 URL | invalid，不生成假定理 |
| L05 | 自引用、A→B→A、多层循环 | 拒绝并报告完整链 |
| L06 | 依赖 unknown/refuted/unsupported | blocked，不作公理 |
| L07 | 同一源被多个入口加载 | 相容快照去重；源/上下文冲突拒绝 |
| L08 | 两个已证明文件到第三文件再到第四文件 | 传递复用真实成功，实际依赖可追溯 |
| L09 | algebra/vector 组合，link-only 阶段 | 实际 proof term 应用两个定理及其前件；不能单靠 positivity 等替代 |
| L10 | 某候选定理未实际使用 | declared/used 分开，报告未使用 |
| L11 | 定理有前提，调用方不能证明 | 不允许用错误实例化获取结论 |
| L12 | 同一公式在不同知识单元/项目中 | 身份不碰撞；不得自动合并不同上下文 |
| P01 | `x²≥0`、非负数加法、平方和 | 固定工具链下 verified、独立重放成功 |
| P02 | `∀ x:Int, x²<0` 或平方减一反例 | 有限反例路径核验 ¬goal 后 refuted |
| P03 | 搜索预算耗尽/真正不能求得证明 | unknown，无成功包，不误报 refuted |
| P04 | Lean 退出0但 proof 依赖 sorryAx（直接/传递） | invalid/reject |
| P05 | 自定义 axiom、native proof axiom | 拒绝；基础公理实际集合明确 |
| P06 | 将目标换成 True 或更改被引用定义 | verifier target/environment mismatch |
| P07 | 从未声明项目定理证明目标 | 拒绝（允许固定基础库，不允许环境串用） |
| P08 | 核验时禁用原 search worker / tactic 入口 | 已保存 proof term 仍可 replay，证明未重新搜索 |
| M01 | §7 square 与同文档数学性质 | scope=program_model，真实模型定义被核对 |
| M02 | 局部变量重绑定、参数顺序、常数返回、零参数 | Lean 模型与真实 CLI Int 结果一致 |
| M03 | 超大整数、负数、零、乘法及多次 rebind | 无溢出、无错误的可变变量处理 |
| M04 | `/`、`//`、`%`、`**`、Float、未标注/默认参数 | unsupported；不降为实数或 Int 除法 |
| M05 | branch、loop、call、Memory、fallthrough、额外 stmt | unsupported，不忽略未支持代码 |
| M06 | alias 缺失、重复、错 arity、无效 link 文字 | invalid，不按相似函数名绑定 |
| M07 | `square` 修改为 `x*x-1` | 旧包 stale；新命题不得 verified，核验反例 x=0 |
| M08 | 数学定理通过传递依赖引用 program_model 定理 | scope 保留 program_model 与相关模型来源 |
| C01 | cold check 与 cache hit | 结果一致；命中仍独立重放，不重新搜索 |
| C02 | 修改依赖公式/源文档/lock/Analysis | 受影响缓存失效，独立目标可复用 |
| C03 | 修改工具链、Mathlib、编译/验证器身份 | 失效或拒绝，不进行版本协商 |
| C04 | 改写 proof payload、manifest digest、目标/span、声明身份 | 拒绝；攻击者重算 digest 也不能绕过 kernel/来源校验 |
| C05 | 导入不可信 .olean 或任意 Lean 源文件 | 拒绝，不进入信任域 |
| C06 | 输出中断、磁盘满、并发写同一目标 | 不暴露有效外观的半成品；不会覆盖源文档 |
| S01 | `../`、符号链接逃逸、绝对路径/URL、特殊文件 | 拒绝，不读取范围外目标 |
| S02 | 文档包含 Lean `#eval`、shell 片段或恶意宏/identifier | 数据保持惰性，不执行、不注入 |
| S03 | 隔离不可用、网络访问、env secret、写可信路径 | 失败关闭；无越权副作用 |
| S04 | 恶意大 AST、深链、超长整数、超大 proof payload | 达到预算及时停止，不 panic/OOM |
| S05 | Lean 子进程挂起、fork 后代、非正常退出 | 终止进程组、清理、准确错误 |
| S06 | 旧 Analysis shape / 错 schema / profile / span | 拒绝并明确上游修复动作 |
| I01 | 干净系统安装通用 tool bundle 后 `marqdo prove check` | 使用真实 MARQDO_BIN，正常工作 |
| I02 | 不安装 Knowledge、View、LLM；关闭网络 | 真实全部数学/程序示例完成 |
| I03 | 导出后在干净 checkout、同源同环境 replay | 真实 proof term 重放，来源可定位 |
| I04 | 无目标、部分失败、工程失败的 text/JSON/退出码 | 符合 §9–10，stdout 不混入进度 |
| I05 | 同输入重复构建、不同 checkout 绝对路径 | 逻辑身份、命题、依赖及结果一致（不承诺搜索生成 proof 字节相同） |

### 13.1 可复现评估及预算（拟定工程门槛，非既有实验）

- 正例固定集合：至少 40 个支持范围内的人工可审查整数命题，其中 ≥10 个明确链接组合、≥5 个跨文件多级组合、≥8 个程序模型；至少 20 个有效但为假的命题、20 个 unsupported/invalid 负例。必须包含全部 §3/7 示例，不只用 `True` 或常数等式作为正例。公开目标、类型、前提、期望及证据。正例集合是已知且特意选择可证明的首版能力夹具，不等同于任意数学命题自动证明成功率。
- 正例集合全部 verified 且全部独立 replay；所有 false fixtures 不得 verified，其中 §13 P02/M07 及至少 10 个指定可核验反例必须 refuted；unsupported/invalid fixtures 不得成功。所有规定的真实链接组合需 actual term 证据。另设探索集记录 unknown，不通过挑选简单命题或改变目标提高成功率。
- 程序模型 differential：至少 10 个支持函数，每个 ≥100 组固定种子输入（含负/零、超大整数、重绑定）；比较真实 `marqdo call` 的 Value Wire Int 与固定 Lean 模型求值，正确率 100%。真实执行仅限 CI 受控测试夹具。不得将此统计宣称完整 Runtime verification。
- 默认资源上限初始建议：128 文档、512 证明单元、64 依赖深度、16 MiB 总 source、64 KiB 单目标 payload、4096 公式 token、128 AST 深度、4096 整数十进制位、16 个量词变量、16 个指数最大值；Proof worker 每目标 wall 30s、全任务 300s，内存 2 GiB、导出 128 MiB、固定 heartbeat 限制，CLI invocation 30s。可按真实工具链 M0 基准明确调整一次默认值（特别是 Mathlib 冷加载 RSS），必须有限且文档与测试一致；不允许因超时静默禁用隔离或资源门禁。
- 记录冷工具链启动、首次证明、链接复用、独立 replay 的 P50/P95、RSS、proof size、actual dependency 数和 CLI 调用数。建议 Linux 4 vCPU/8 GiB、依赖已安装、至少 10 次冷与 30 次热测。小型 ≤20 目标组合项目冷核验 ≤60s、缓存重放 P95 不高于冷证明的 1.2 倍且不得调用搜索。若 Lean 启动占主导则分析批处理/同一可信环境复用，记录实际测量与原因；不得用另一套核验协议或省略重放达标。正式性能阈值在 M0 根据实测锁定，后续只能以审查和证据调整，正确性门禁不变。

## 14. 发布、代码质量与 Definition of Done

发布前必须真实执行（以最终仓库脚本路径为准，命令不能只是示意未实现）：

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
# 在锁定 lean/ 项目执行 lake build 及独立 replay / axiom / negative tests
# 构建最终 Tool bundle；在干净环境安装并运行 §9 全链路和恶意制品测试
```

M0 后 README 必须提供实际可复制的 Lean build/verify/replay 命令、固定依赖安装方式与测试脚本名称。CI 应使用固定上游 commit/真实 CLI release binary SHA、Prove SHA、Lean/Mathlib 版本及后端摘要；记录平台、依赖锁、命令、退出码、日志、测量数据、成功/失败用例数量和发布包 digest。历史 CI、mock proof、手工复制的 PASS、规划中功能均非当前证据。未验证 Windows/macOS 不宣传支持。静态审计发现的上游缺口未合并前可以开发独立公式/Lean 原型，但不能宣布 real CLI 集成完成，不能建立长期临时 parser 绕过上游。

最终完成标准（全部必须满足）：

- [ ] 作者只需 `.mq.md` 中清楚的数学公式和 Markdown 链接，无手写 Lean/证明表格/额外知识文件。
- [ ] 目标选择、类型和量词映射、链接解析均确定且通过正反例；不猜测含义。
- [ ] 基础数学命题、跨文档及多级组合证明真正可用；已验证定理可被精确实例化；actual term 检查通过。
- [ ] 唯一 Lean 后端的搜索和独立核验分离；实际命题、定义、公理、proof term、来源闭包均正确绑定；不可信输入不能执行任意代码。
- [ ] 保存的 proof 可在干净进程独立重放，无需 tactic 搜索、LLM、网络或外部知识系统。
- [ ] 有限程序桥接全部支持项有真实 CLI 语义对照；所有范围外功能显式拒绝；不宣称验证 Runtime。
- [ ] 所有必需测试与负例通过，零虚假 verified，反证只在核验否定命题后成立。
- [ ] 缓存失效、篡改拒绝、隔离、资源预算、路径、原子写入及冷安装通过真实测试。
- [ ] 当前 CLI 公共边界联调完成，manifest 精确契约；无新 core 专用功能、无旧协议兼容实现。
- [ ] 代码分层清晰，README/示例/唯一现行规范与实际行为相符；没有空壳 API、TODO 冒充实现、隐藏降级路径。
- [ ] 同 SHA CI、Lean 核验记录、评估数据与发布包摘要可供独立审计。

满足上述条件即可以发布首版，不因尚不支持任意 LaTeX、实数/矩阵、循环/递归、浮点、外部世界或一般自动证明而延迟。任何新能力必须首先提供可读文档例子、确切语义、受信边界、复用的后端能力和独立可验收条件，不以“完整通用证明”作为无穷开发任务。

## 15. 核心决定与参考资料

本设计主动选择了：一个 `证明依赖` 章节约定；一个明确 display 公式；显式整数域；不集成 AI；基础定理依赖和程序模型对象共用精确 Markdown 链接；只允许有限无调用整数程序模型；固定 Lean+Mathlib 后端及独立安全 proof replay；两业务命令；内容寻址缓存而非数据库。选择是为了把复杂性限制在必要的编译边界内，非因为已实测其全部工程行为。具体 Lean toolchain、官方 proof export/replay API 和性能仍需 M0 原型验证；这是真正的技术阻塞，不是允许跳过的可选项。上游原公共 Analysis Issue 必须先完成联调；本次没有新增 CLI Issue，也未改动仓库。

参考资料：

- Marqdo CLI 当前源码与规范：<https://github.com/cflmy/marqdo-cli/tree/e6066e6ba91981b7d2bc55191b7eb54387ee34d3>；重点为 `spec/analysis.md`、`spec/cli-tool.md`、`spec/markdown-profile.md`、`spec/mapping.md`、`spec/references.md`、`spec/evaluation.md`、`docs/adr/0068-single-current-public-contracts.md`。
- Lean Language Reference, [Validating a Lean Proof](https://lean-lang.org/doc/reference/latest/ValidatingProofs/)：可信目标、kernel 重放、潜在恶意输入的独立校验及 .olean 边界。
- Lean Language Reference, [Axioms](https://lean-lang.org/doc/reference/latest/Axioms/)：传递公理审计、sorry/native 风险。
- [Theorem Proving in Lean 4](https://leanprover.github.io/theorem_proving_in_lean4/)；[Mathlib](https://github.com/leanprover-community/mathlib4)：复用已有逻辑与数学库，而非在 Rust 重写证明器。

---

**最终目的：让人类和 AI 共同维护可阅读的数学知识，让链接成为可核验定理组合的入口，让经过核验的知识能够继续被引用。Lean 是后端，不是作者的负担；证明能力有限，但其结论必须可靠。**
