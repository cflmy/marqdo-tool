# RFC-LINT-0001：Marqdo 可读执行文档规范与 `marqdo-lint` 独立工具开发方案

> **状态：Proposed（待讨论、未实现）**  
> **定位：** 独立 CLI Tool + 一套以「阅读体验」为中心的可执行文档风格规范。不是传统源码 formatter，也不是新版语法定义。  
> **审阅基线：** `cflmy/marqdo-cli` `master@f7a5a7b0163bf5229ed09adfffd892f9899e6667`；旧版风格来源 `cflmy/marqdo@1c55baabd570e18b9da8f9057cef2f848e176690`。开始开发前必须刷新 SHA 和文档协议。  
> **权威语义来源：** `spec/mapping.md`、`spec/markdown-profile.md`、`spec/analysis.md`、`spec/schemas/analysis.schema.json`、`spec/cli-tool.md`。所有风格建议均从属于 Marqdo 实际语言语义。
> **目标受众：** 未阅读任何历史讨论、准备独立实现 `marqdo-lint` 的开发者、贡献者和 `.mq.md` 作者。  
> **发布原则：** 冻结 Marqdo 核心二进制；只增加 Lint 的仓库、规则、配置和测试，不为 Lint 新增核心指令或私有 ABI。

---

## 0. 决策摘要：这份 RFC 要改变什么

Marqdo 不是「在 Markdown 中放几段代码」。它要求读者**首先读懂一篇有结构的技术文档，同时能够明确辨认真正执行的语句**。

旧版 Marqdo 的 `1.`、`2.` 直接决定分支，`-` 直接决定循环，列表的缩进承载控制体；旧版 v0.3 还倾向用粗体表示执行、斜体表示返回。新版 RFC-LANG-0002 不再让这些 Markdown 标记决定控制流：**`if/else/while/end/return` 是执行语义，Markdown 列表只是容器**。但这不意味着作者应放弃旧版有机的可读结构。

本 RFC 的规范性决定：

1. **保留旧版「视觉结构映射执行结构」的作者习惯，作为强烈推荐而非编译条件。** 分支的第一个列表项以 `if` 载体开头；后续分支项以 `else` 载体开头；循环的无序列表项直接以 `while` 载体开头；控制体缩进到对应项内部。
2. **在 `@exec` 中直接写无标记的、自然流畅的叙述性文字。** 不强迫把普通说明移入 `@knowledge`，更不应该创造 `# comment` 等非 Markdown 评论语法。
3. **`@knowledge` 负责真正需要惰性 Markdown 富文本的知识与设计依据。** 因为在 `@exec` 中，`Strong`、`Emph`、行内 `Code` 都是可执行载体，解释文字中随意加粗/斜体/反引号可能意外引入语句。
4. **严禁「列表项只是说明、真正的 `if` 在下一块」的假结构。** 列表应当直接包含控制关键字，而不是在远处写控制语句。
5. **评分不是目的，文档可读是目的。** 提供稳定、可解释的确定性度量与非强制的人审建议，不为获得高分而堆砌空洞文字。
6. **所有自动修复必须语义等价。** 不以文本漂亮为由移动/删掉载体或改变 AST 执行投影。

### 0.1 速览：正确结构与错误结构

**不推荐：列表项与控制结构脱离**

````markdown
1. 首先判断用户是否有会员资格。

   `if 是否会员`

   **最终价格 = 原价 * 9 // 10**

   `else`

   **最终价格 = 原价**

   `end`
````

这不是把条件分支组织成两个列表项，而是把一整段 `if/else/end` 塞到一个名叫「首先判断」的列表项内。数字「1」只起装饰作用；读者看不到与 `else` 对称的结构。Lint 应报告 `MQD-BRANCH-001`，展示下方改写。

**推荐：Markdown 分支项与执行分支头精确对应**

````markdown
## @exec 计算会员价格

根据用户的会员身份计算最终支付金额。会员享受九折优惠，
非会员维持原价。采用整数运算，避免金额处理中的浮点误差。

`params(原价: Int, 是否会员: Bool)`

1. `if 是否会员`：会员享受九折优惠。

   为保持金额计算的确定性，先乘以九，再进行整数除法。

   **最终价格 = 原价 * 9 // 10**

2. `else`：其余用户保留原价。

   **最终价格 = 原价**

`end`

计算结束后返回最终应付金额。

*return 最终价格*
````

**理解要点：** `1.` 和 `2.` 是给人阅读的分支臂；`if/else/end` 是给解释器的真正控制语义。控制语句恰好位于各自分支臂的开头，因此**同一段 Markdown 对人和机器都保留一致的结构**。单独的 `end` 显式关闭整个分支组。`*return ...*` 选用斜体只是风格建议；在当前新版内核中斜体、粗体与行内代码均可承载任何有效语句。

---

## 1. 作者必须首先理解的语言事实

### 1.1 当前语义，不得由 Lint 擅自修改

| 源 Markdown | 新版解释器语义 | 推荐风格解释 |
|---|---|---|
| `# @exec 业务` | H1 设置子树的 Exec 模式/命名空间 | 一个主题/模块的执行语境 |
| `## @exec 函数` | H2 Exec 是可调用函数 | 一项有明确目的的可执行文档 |
| `## @knowledge 规则` | H2 Knowledge 是惰性知识单元 | 独立的规则、推导、文档依据 |
| 普通段落（无执行载体） | 不产生运行时语句 | 执行意图、过程说明、限制和理由 |
| `**语句**` | 可执行载体 | 建议用于赋值、计算、显式副作用 |
| `*语句*` | 可执行载体 | 建议用于 `return ...`（复用旧版的视觉偏好） |
| `` `语句` `` | 可执行载体 | 建议用于 `params` 和 `if/else/while/end` |
| `1.`、`2.` | Markdown 有序列表容器 | 建议标记分支臂，绝不单独改变分支语义 |
| `-` | Markdown 无序列表容器 | 建议标记循环，绝不单独改变循环语义 |
| `>` 引用块 | Markdown 容器 | 可用来突出调用、结果或引用，但不自动调用 |
| 缩进、空行 | Markdown 文档结构/呈现 | 推荐表达语义层级；错误缩进可能生成代码块或改变容器 |
| `###` 小节 | H3+ 分段，不创建新函数 | 较长函数的阅读章节；控制块不可跨 heading 段 |
| `params(...)` | 函数签名；必须是函数首个可执行载体，且是直接子载体 | 不放入列表或引用块 |
| 代码围栏、数学公式、表格 | 惰性资源/数据 | 不能因为看起来像代码就将其计作执行语句 |

**重点：** 不要把旧版 v0.2/v0.3 的运行规则（列表即分支、斜体即返回等）偷偷引进新版编译器。Lint 只是可配置的**作者风格层**。Lint 必须忠实使用新版唯一语义、当前 Markdown AST 和已绑定的静态 Analysis。

### 1.2 `@exec` 与 `@knowledge` 的职责

- `@exec` 是文档与执行并存的自然场所。普通叙述文字直接写在这里，不需要 Markdown 额外注释符号。也不要要求每一行自然语言使用 `@knowledge` 标记。
- `@knowledge` 适合保存无需执行的定理、制度依据、设计推导、GFM 表格，以及带有加粗、行内代码等丰富排版的解释。
- 不得建议为了给分支添加注释而在**未关闭的 `if`、`while` 中插入标题模式切换**。控制块不能跨 heading 段；应在当前分支臂内写普通文字，或者在完整函数之外用链接引用独立知识。
- `@exec` 里的自然文字无需特殊标记，但**粗体、斜体、行内反引号必须谨慎**，它们仍是执行载体。例如 `这是 **特别重要** 的处理` 在 Exec 范围可能被解释成对符号 `特别重要` 的求值，而不是强调。需要强调时可重写普通句子，或放入独立的 `@knowledge` 单元。

---

## 2. 核心视觉语法：控制流和 Markdown 必须形成有机映射

### 2.1 分支：每个有序列表项对应一个分支臂

强烈推荐如下形态：

````markdown
1. `if 余额 >= 金额`：余额充足，可以继续扣款。

   **扣款后余额 = 余额 - 金额**

2. `else`：余额不足，不能扣款。

   **扣款后余额 = 余额**

`end`
````

**Lint 必须识别：** 首个有序列表项的**首个可执行载体**是 `if`；第二项的首个可执行载体是 `else`，两个载体都位于同一个列表的相邻兄弟 `Item` 中；各分支动作位于对应列表项子树；`end` 在相同函数 heading 执行段中关闭分支。列表项紧邻关键字后的无标记叙述属于同一个 Markdown Item 的自然说明，不会被执行。

**要反对的形态：** `1. 开始判断 ...` 后很远才出现 `if`；把 `else` 放在首个列表项内部；一个 `1.` 包着整个 `if/else`；在 `else` 后继续写「1. 新规则」却没有逻辑对应关系。它们不是执行错误，但阅读结构与执行结构不匹配。

**不存在独立 `elif` 的基线：** 若当前语义尚不支持 `elif`，绝不能在规则和自动修复中假设 `elif` 已实现。多条件链使用显式嵌套 `else` + `if`，尽可能在渲染中展示嵌套关系；可以给「多层重复嵌套」信息提示，但不能私自合成 `elif`。

### 2.2 循环：无序列表项直接承载 `while` 条件

````markdown
## @exec 求整数列表之和

逐项求和，累积已经处理过的元素；最终返回全部元素之和。

`params(数字列表: List)`

**位置 = 0**

**总和 = 0**

- `while 位置 < 长度(数字列表)`：每次处理当前下标的一个数字。

  把当前数字加入累计结果，再前进一个位置。

  **总和 = 总和 + 数字列表[位置]**

  **位置 = 位置 + 1**

  `end`

循环完成后，返回累计值。

*return 总和*
````

无序列表项就是**一个循环的视觉容器**：`while` 是它的第一个执行载体；随后的普通叙述与赋值缩进于同一项；`end` 建议位于同一个列表项的最后。这样渲染出来可以直接看到「这一项持续执行一段过程」，与旧版 `-` 标记循环的阅读逻辑吻合。

如果单个函数有多个顺序循环，采用多个无序列表块，或用 `###` 阅读小节分隔**已闭合**的循环。不能把几个循环随意并进一个 `-` 项，让它看似只有一个循环。

### 2.3 嵌套：使用嵌套列表，而不是只缩进空格

````markdown
## @exec 检查库存并累计可用量

只在仓库启用时统计库存；对每个未统计条目进行累计。

`params(仓库启用: Bool, 数量列表: List)`

**总量 = 0**

**位置 = 0**

1. `if 仓库启用`：仅在启用状态下统计库存。

   - `while 位置 < 长度(数量列表)`：按位置依次统计。

     **总量 = 总量 + 数量列表[位置]**

     **位置 = 位置 + 1**

     `end`

2. `else`：仓库未启用时，总量保持为零。

   不执行任何库存统计。

`end`

*return 总量*
````

**强制执行的原则：** 应根据真正的 CommonMark AST 判定嵌套，不能靠猜测「这一行左边有 4 个空格」就认为它属于上一项。对于嵌套列表，使用符合 CommonMark 的 continuation indent，并建议把子项中的行为归入对应容器。缩进四个空格在错误的上下文里可能形成 `CodeBlock`（惰性资源），这会让原本的执行载体不再执行。因此 Lint 的缩进修复绝不可仅做文本替换。

### 2.4 `end` 的视觉位置

- `if`/`else` 分支组：建议把 `end` 作为列表之后的独立执行载体，视觉上封闭整个分支组。
- `while`：建议让 `end` 位于对应无序列表项的末尾、和循环体同属一个项，以便表达范围。
- 若缩进方案意外导致 `end` 被解析成代码围栏、缩进代码块或其他惰性节点，应报告阻断级别的**语义不匹配**，而不是直接补空格。
- 这些是视觉规范，不改变解析器要求；是否合规由 AST 位置与执行 IR 共同决定。

### 2.5 表达「调用」而非堆叠语句

旧版的引用块 `>` 与调用有紧密视觉联系；新版 `>` 只是 Markdown 容器。Lint 可以建议把**一个长步骤中的关键调用**用独立的可执行载体表示，并在调用附近解释作用，例如：

````markdown
执行前先验证输入，只有验证成功才进入下一步。

**校验结果 = 校验输入(数据)**
````

如果用户明确希望强调一个需要关注的调用，也可以在引用块中保留一个载体，但应标注为可选的**展示风格**，不得把 `>` 误称为调用操作符或普遍强制使用。禁止为了视觉显眼在不清楚来源的代码上套入链接，避免改变调用绑定。

---

## 3. 函数的内容不是注释，而是「可执行知识说明」

### 3.1 每个公开 Exec H2 至少回答四个问题

| 问题 | 作者应表达的内容 | 自动化检测策略 |
|---|---|---|
| **做什么（What）** | 业务目标、最终产物 | 函数头后、首个执行载体前存在一段非空普通叙述 |
| **为何如此（Why）** | 选择此算法/策略/边界的动机 | 启发式提示；无法仅靠关键字自动证明解释是否合理 |
| **如何生效（How）** | 处理顺序、条件、重复、真实副作用 | 对复杂分支/循环/外部调用邻近解释率做结构化检测 |
| **结果与限制（Result/Boundary）** | 返回值、单位、失败结果、不可用情形 | 函数结尾附近有面向读者的结果说明；允许结构化表格作补充 |

这是作者指南，而不是要求每个函数机械填写四个固定小标题。可以用自然段写成流畅技术文章；大型函数可用 `###` 阅读章节。**分支内部的普通说明尤其重要**：函数开头一句「处理会员」并不等于已经解释了折扣为何采用整数截断。

### 3.2 不要把冗长误认为可读

下面不算高质量说明：

> 下一步执行第一步。然后执行第二步。之后做第三步。这样便完成了处理。

下面是有实际信息量的说明：

> 为避免金额精度问题，先乘以折扣分子，再执行整数除法；若业务要求四舍五入，则不能沿用这里的截断规则。

`marqdo-lint` 可以检查说明是否存在、位置是否合适、是否重复、是否明显为无语义模板；**不能使用文字数量声称已经验证解释正确**。尤其不能依赖默认开启的大模型自动判定作者的业务设计正确性。

### 3.3 较长函数使用小节组织阅读

````markdown
## @exec 处理账单

本文档负责读取金额、核验资格、计算应付额，最后返回结果。

`params(金额: Int, 会员: Bool)`

### 输入约束

金额以最小货币单位表示。

### 资格判断

1. `if 会员`：享受折扣。

   **应付 = 金额 * 9 // 10**

2. `else`：保持原价。

   **应付 = 金额**

`end`

### 返回

返回整数金额；本函数不会主动扣款。

*return 应付*
````

`###` 是阅读章节，不是嵌套函数。在当前语言中，**一个 `if` 或 `while` 及其配套 `end` 必须位于同一 heading 执行段**，因此示例把整个条件组放在「资格判断」段，不在中间插入新标题。

---

## 4. 推荐的执行载体排版约定（仅 Style，非语义）

| 意图 | 推荐源码 | 原因 |
|---|---|---|
| 函数签名 | `` `params(数据: List)` `` | 独立、易识别，保持 H2 直接载体 |
| 条件臂 | ``1. `if 条件`：这条分支的作用。`` | 数字与条件头绑定，便于纵向扫描 |
| 默认臂 | ``2. `else`：不能满足条件时的行为。`` | 与前项对称 |
| 循环 | ``- `while 条件`：这轮循环处理什么。`` | 无序项即循环视觉容器 |
| 普通计算 | `**结果 = 表达式**` | 在叙述中形成清楚的执行焦点 |
| 有副作用调用 | `**结果 = 某函数(输入)**` | 明示动作及接收结果；叙述解释权限和失败 |
| 关闭控制块 | `` `end` `` | 易扫描控制边界 |
| 返回 | `*return 结果*` | 与旧版「斜体表示返回」的视觉约定兼容，但语义仍由 `return` 决定 |
| 普通说明 | 不加 Markdown 执行载体标记 | 同一可执行文档中的自然语言 |
| 复杂知识说明 | 独立 `@knowledge` + 可寻址链接 | 允许自由富文本而不误触发执行 |

**禁止出现的旧语义描述：**「强制 `**` 才能执行计算」「用 `*` 自动返回」「出现 `1.` 就是 if」「出现 `-` 就是 while」。当前三种可执行载体等价，类型由载体里的关键字、赋值和表达式决定。

---

## 5. 叙述度量及可读性诊断

### 5.1 三个不同维度，不得混为单一分数

**Narrative Ratio（叙述占比）**：默认实验阈值 `0.50`，继承旧版 `lib/lint/narrative.mq.md` 中「叙述不少于一半」的理念，但采用以下更精确的*新定义*，不得冒称与旧工具数值可比。

对一个 Exec H2 函数，在其所有 Exec heading 段内：

- `N` = 普通叙述文本 Unicode 字符数（剔除仅空白、标点、纯标记与执行载体内部字符；不统计 `@knowledge` 中的文字）。表格单独统计，不直接参与主比率，避免通过插入巨大数据表刷分。
- `E` = 全部可执行载体内部的 Unicode 字符数，包括 `if/else/while/end/return/params`，不含 Markdown 包裹符号。
- `R = N / (N + E)`；当分母为零时为 `not_applicable`，而非直接得满分。

检测阈值采用分层策略：≤4 条语句的平凡辅助函数默认只给 informational，不因叙述比例直接失败；>4 条语句或包含分支、循环、副作用的公开函数，默认 `R < 0.50` 提示 warning。项目配置可调整为 0.35、0.50 或其他值；旧版 50% 是风格启发，不是新版语言强制语义。

按代码点数统计而不是字节数，避免中文被 UTF-8 字节数人为抬高；生产实现要明确 Unicode grapheme/代码点选择并有测试（默认代码点，NFC 归一化只用于统计、不能修改源码）。

**Structural Alignment（阅读结构对齐）**：分支头是否位于有序列表项开头、循环头是否位于无序列表项开头、嵌套项是否对应嵌套控制、关闭标记是否明显、是否有跨段执行风险。它是 Lint 的主打质量维度，优先级高于比例。

**Explanation Coverage（关键逻辑解释覆盖）**：每个公开函数是否有入口说明；每个非平凡 `if`、`while` 附近是否有解释；外部 I/O 是否说明效果、约束或失败处理。先做可判定的「存在/位置」检测，再以人审质量清单辅助。不得把「存在字数」直接等同于解释正确性。

### 5.2 不合理的计数方式

- 不把已关闭的 `@knowledge` 大段说明算进旁边函数的执行叙述比率；否则可以通过贴知识文章掩盖不可读的执行体。
- 不把每个 Markdown 标题名、YAML、代码围栏内部、表格数据默认视为普通叙述。
- 不把重复的套话当作高质量的解释；长度与内容质量分开报告。
- 不因作者只用一句简明说明就判定解释错误；可判定规则只审查存在、位置和结构。
- 可选 AI 文档评审必须明确 opt-in、报告不确定性，禁止默认上传文件或秘密；绝不自动改动执行载体。

---

## 6. 规则目录（稳定 Rule ID）

| Rule ID | 默认级别 | 检测目标 | 推荐修复 |
|---|---|---|---|
| `MQD-DOC-001` | warning | 公开 Exec H2 首个执行载体前缺少目的说明 | 在函数开头说明做什么和作用 |
| `MQD-DOC-002` | info | 缺少结果/异常边界说明 | 在返回处说明结果 |
| `MQD-DOC-003` | warning | 超过规模门槛的函数叙述比率低于配置阈值 | 解释关键控制与设计理由，勿注水 |
| `MQD-DOC-004` | info | 长函数缺少阅读章节或章节过碎 | 按自然业务阶段组织 |
| `MQD-BRANCH-001` | warning | 一个编号项内包含整段 `if/else` | 不同分支臂拆成同一列表的兄弟项 |
| `MQD-BRANCH-002` | warning | `if`/`else` 不是有序列表项的首个执行载体 | 将关键字直接附着在列表标记上 |
| `MQD-BRANCH-003` | warning | `if` 与 `else` 不在同一有序列表的相邻兄弟项 | 使用一组真正的 Markdown 分支项 |
| `MQD-BRANCH-004` | info | 非平凡分支缺少自然文字解释 | 在各列表项头后说明判断意义和作用 |
| `MQD-LOOP-001` | warning | `while` 不是无序列表项的首个执行载体 | `- ` 加循环关键字、循环体内缩 |
| `MQD-LOOP-002` | info | 循环缺少说明处理对象或终止方式 | 在循环项加入自然叙述 |
| `MQD-LOOP-003` | warning | 执行嵌套与 Markdown 列表嵌套明显不一致 | 根据真实 AST 形成嵌套项 |
| `MQD-CTRL-001` | warning | `end` 的视觉位置与其控制块脱节 | 靠近可阅读的控制边界 |
| `MQD-PROSE-001` | warning | `@exec` 解释文字中混入意外的粗体/斜体/行内代码载体 | 改成普通叙述或移到 Knowledge |
| `MQD-PROSE-002` | info | 显式副作用缺少临近说明 | 说明授权、失败情形和后果 |
| `MQD-PARAM-001` | info | 公开输入缺少单位、含义或约束说明 | 在签名前后解释输入 |
| `MQD-STYLE-001` | info | 返回未使用斜体载体或普通赋值未使用粗体 | 可选视觉约定，绝不改变语义 |
| `MQD-KNOW-001` | warning | 把简单解释过度切成 Knowledge/Exec，或跨 Heading 关闭控制块 | 在 Exec 内写普通叙述，控制块单段闭合 |
| `MQD-SAFETY-001` | error | 候选自动修复与原始控制流不等价或无法证明等价 | 拒绝写回，仅提供人工建议 |

规则的 `warning` 是**风格提醒，不是语言错误**。配置可以为规则启用更严格的 CI 失败门槛，但不得把不使用编号列表的合法 Marqdo 误称为非法程序。Rule ID 具有兼容性约束；更改检测含义应升级规则语义版本并记录迁移。

### 6.1 诊断必须解释「为什么」

```text
index.mq.md:13:1  warning MQD-BRANCH-001
  当前一个编号项内同时出现 if 和 else。
  损失：读者看不到与 if 对等的第二个条件分支；数字 1 只是装饰。
  建议：1. `if 条件`：...  与 2. `else`：... 分别成为同一个列表的兄弟项。
  语义：列表仍是 Markdown 容器，if/else/end 才是执行控制关键字。
  修复级别：manual（不得自动修改列表/执行结构）。
```

每项规则必须给出一组可运行正例/反例、AST/IR 依据、严重度与安全修复等级；不得仅仅输出「代码风格不规范」。

---

## 7. 技术架构：modules[].document × Analysis revision 3

**绝不能只用行首正则或缩进计数推断执行流。** 最重要的实现是建立两种视图的对齐关系：

- **Markdown 视图：** `modules[].document` 是冻结 Markdown Profile 下的 canonical AST；`List(ordered,start,tight) → Item → Paragraph → Code/Strong/Emph` 保留结构和 UTF-8 byte span。
- **执行视图：** `marqdo check FILE --emit path` 成功后，取得 Analysis revision 3 的函数、语句、控制结构、静态调用绑定和 source span。Markdown 排版结构由同一 artifact 的 `modules[].document` 提供。
- **源码快照：** `modules[].source` 是唯一源码；先校验 `sha256(source) == source_digest`，再用 span 截取载体原文、自然语言和空行。不重新打开 `relative_path`。

语言验证失败时 `check --emit` 不产生 Analysis 工件；Lint **必须区分「分析不可用」与「没有检测到违规」**，返回 `analysis_incomplete` 和退出码 2。没有 artifact 时不运行依赖 document 的规则，不开发第二套 Marqdo 解释器或用正则重新解释控制流。

### 7.1 内部数据模型

```text
SourceSnapshot
  ├── path / source_digest / source_bytes / line_index
  └── exact_source_spans

MarkdownTree
  ├── nodes / parent_index / heading_segments
  ├── list_groups / list_items / prose_fragments
  └── executable_carriers (Code | Strong | Emph)

ExecutionProjection
  ├── analysis_version / module_id / function_id
  ├── bound_calls / params / return / branch / loop
  └── semantic_statement_spans

ReadableControlTree（只用于 Lint，非解释器）
  ├── BranchLayout → OrderedList → IfArm + ElseArm + End
  ├── LoopLayout   → UnorderedItem → While + Body + End
  ├── NarrativeBlock → Owner Function / Control Item
  └── AlignmentDiagnostics

RuleContext = SourceSnapshot + MarkdownTree + ExecutionProjection
Diagnostics = RuleId + Severity + SourceSpan + Explanation + Recommendation
```

### 7.2 关联算法（原则，不要误当可编译伪代码）

```text
for each function in Analysis:
  find its Exec H2 and all owned execution segments
  collect Markdown carriers in document order
  correlate carriers with actual IR statement/control spans

  for each Branch:
    locate first `if` carrier's nearest ListItem
    assert style: parent list ordered
    assert style: first executable carrier in that item is `if`
    find matching `else` carrier by source-order and semantic nesting
    assert style: matching `else` lives in the NEXT sibling Item
    assert style: both items are in the SAME ordered List
    ensure body carriers of each arm belong to their Item subtree
    locate closing `end`; check visual proximity, not inferred semantics

  for each Loop:
    locate `while` carrier's nearest ListItem
    assert style: parent list unordered
    assert style: `while` is the item's first executable carrier
    ensure body/closing `end` visually belong to the same Item
    compare nested Markdown item tree with nested semantic control tree
```

细节：当前 Analysis revision 3 为分支臂、循环和跳转提供明确 span；实现按 span 与语句体路径关联，不能虚构 Analysis 未提供的字段。若关联不唯一，应返回 `analysis_incomplete` / 低置信度提示而非冒险断言。

---

## 8. 独立工程架构，不要把 Lint 塞进 CLI

建议一个独立的 `marqdo-lint` 仓库，借助既有 Tool v1 安装为 `marqdo lint`，不新增 `marqdo-cli` 的 `Command::Lint`，不依赖私有 `marqdo-ir` / `marqdo-frontend` Rust crate。

```text
marqdo-lint/
├── README.md
├── tool.json
├── Cargo.toml 或 pyproject.toml  # 只选一个实现语言
├── src/
│   ├── cli/             # lint / explain / rules / fix
│   ├── input/           # 只调用公开 CLI，读取 Source / AST / Analysis
│   ├── model/           # SourceSnapshot / ReadableControlTree
│   ├── alignment/       # AST 与 IR 结构映射
│   ├── rules/           # 稳定 Rule ID 与纯规则
│   ├── metrics/         # 叙述占比、逻辑说明覆盖
│   ├── diagnostics/     # human / JSON
│   ├── config/          # TOML，规则与 profile
│   └── fix/             # 只做可证明安全的修复
├── examples/            # good / bad / nested / knowledge
├── tests/               # rules / golden / metamorphic / blackbox
└── docs/                # AUTHORING_GUIDE / RULES / ARCHITECTURE
```

建议命令：

```shell
marqdo lint index.mq.md
marqdo lint . --profile recommended
marqdo lint . --format json
marqdo lint explain MQD-BRANCH-001
marqdo lint rules
marqdo lint index.mq.md --fix safe
```

默认不需要后台服务、IDE 私有协议、云端 API、AI 评分、知识仓库、第二套编译器。功能必须可以从冻结 CLI 的公开接口取得；若某个分析字段确实缺失，应该先用文档级 AST + SourceSpan 恢复，并通过真实 Fixture 验证必要性，不能为了一个 Lint 风格规则直接修改语言内核。

### 8.1 配置样例

```toml
schema_version = 1
profile = "recommended"
min_narrative_ratio = 0.50
short_function_max_statements = 4

[rules]
"MQD-DOC-003" = "warning"
"MQD-BRANCH-001" = "warning"
"MQD-LOOP-001" = "warning"
"MQD-STYLE-001" = "info"

[fix]
mode = "safe-only"
require_semantic_equivalence = true
```

Profiles：`recommended` 正常推荐，`strict-doc` 教学/公开 API，`minimal` 短脚本，`migration` 从旧版迁移但绝不模拟旧解释器。支持针对项目的规则等级调整、单条抑制及抑制原因。语言检测只能影响解释用语，不能改变解析规则。

### 8.2 Lint JSON 输出（独立版本）

```json
{
  "schema": "marqdo.lint",
  "schema_version": 1,
  "source": {"path": "index.mq.md", "digest": "sha256:<digest>"},
  "diagnostics": [{
    "id": "MQD-BRANCH-001",
    "severity": "warning",
    "span": {"start": 120, "end": 160},
    "related_spans": [],
    "message": "一个编号项内包含 if 和 else。",
    "reason": "列表应以不同项目直接呈现每个分支臂。",
    "suggestion": "把 else 移至同一有序列表的第二个 Item。",
    "fix_safety": "manual"
  }],
  "analysis_status": "complete",
  "metrics": {"narrative_ratio": 0.51, "measurement_version": 1}
}
```

实际版本必须定义 `source.digest` 的真实 SHA256 表示、排序、schema，空值和多模块输出格式。不要让 CLI / 编辑器 / JSON 各实现一套规则。退出码约定：`0` 检查正常且未越过 CI 阈值；`1` Lint 风格诊断达到失败条件；`2` 工具失败/协议不兼容/配置错误，不允许误报为风格违规。

---

## 9. 自动修复必须保护实际语义

第一版 `--fix safe` 不允许自动重排 `if/else/while/end`、移动列表项、改变 `@exec/@knowledge`、调整标题、移动执行载体或替换粗体/斜体/行内代码。即使视觉上显而易见，移动列表成员可能改变 Markdown AST、源码 span 与实际执行顺序。

允许的修复只限**能证明安全**的局部空白处理；工具必须比较修改前后：

1. 使用相同 Marqdo 版本与 profile 重新检查。
2. 比较函数、参数、调用绑定、完整执行载荷序列及控制结构。
3. 对源位置/摘要等纯位置数据做规范化后比较语义 IR 指纹；不能直接比较完整 Analysis JSON（格式修改会改变 span/digest）。
4. 任何歧义、无法取得 Analysis 或不等价都禁止写回，只打印人工建议。
5. 保存前支持 diff、原子写入，工具错误不覆盖源文件。

增加 `1.` / `-` 或将 `else` 移到下一项，第一版一律属于 `manual fix`。Lint 的核心价值是**教用户重写可读文档**，不是自动把程序改成某种版式。

---

## 10. 必须交付的示例与黑盒测试

### 示例 A：合法但不符合推荐风格

````markdown
## @exec 判断

根据整数是否为正，返回 1 或 0。

`params(x: Int)`

`if x > 0`

**结果 = 1**

`else`

**结果 = 0**

`end`

*return 结果*
````

期望：Marqdo 编译合法；`MQD-BRANCH-002` 风格 warning；禁止称「语法错误」。

### 示例 B：有序列表形成两个对等分支

````markdown
## @exec 判断

判断输入金额是否非负，返回布尔值。

`params(金额: Int)`

1. `if 金额 >= 0`：允许零与正值。

   **结果 = true**

2. `else`：负数金额非法。

   **结果 = false**

`end`

*return 结果*
````

期望：通过分支布局规则。

### 示例 C：嵌套循环与分支

````markdown
## @exec 统计启用仓库的总库存

仅对启用的仓库执行库存统计。列表中的数量逐项累加。

`params(启用: Bool, 数量: List)`

**总量 = 0**

**位置 = 0**

1. `if 启用`：仓库启用后才统计库存。

   - `while 位置 < 长度(数量)`：每轮统计一个条目。

     **总量 = 总量 + 数量[位置]**

     **位置 = 位置 + 1**

     `end`

2. `else`：不启用的仓库不参与统计。

   总量保留初始值。

`end`

*return 总量*
````

期望：Markdown 子列表与实际嵌套控制一致。**注意：** Markdown 空项、缩进、换行与 AST 由实际解释器决定；不能凭文本外观直接认定样例已通过。首次落地时必须运行冻结 CLI 并保存真实 AST/Analysis Golden。

### 基础测试矩阵

| ID | 输入场景 | 期望 |
|---|---|---|
| T01 | `1. if` / `2. else` / `end` | 通过布局检查 |
| T02 | `1. 先判断` 包含整个 `if/else/end` | `MQD-BRANCH-001` |
| T03 | 无列表 `if/else` | 编译合法，风格提醒 |
| T04 | `if` 在 Item 的第二个载体 | `MQD-BRANCH-002` |
| T05 | `if` 与 `else` 分属于不同列表 | `MQD-BRANCH-003` |
| T06 | `- while` 开头且 `end` 同项 | 通过循环布局 |
| T07 | `1. while` | `MQD-LOOP-001` |
| T08 | 有序列表内嵌无序列表 | 区分分支/循环嵌套 |
| T09 | 无序列表内嵌有序列表 | 区分循环/分支嵌套 |
| T10 | 两个顺序 `while` | 不误判为一个循环 |
| T11 | `end` 在代码围栏 | 编译不应当将其视为结束 |
| T12 | 4 空格缩进被解析成 indented code | 不执行隐藏语句；Lint 不补错 |
| T13 | `@knowledge` 含强/斜/行内代码 | 全部惰性，不计 Exec 叙述占比 |
| T14 | Exec 中无标记中文说明 | 是叙述而非执行 |
| T15 | Exec 中无标记英文说明 | 是叙述而非执行 |
| T16 | Exec 中 `**重要**` | 不会当作普通注释 |
| T17 | H2 的 `params(...)` 直接载体 | 签名位置正确 |
| T18 | `params(...)` 被移入列表项 | 语言报签名位置错误，不自动修 |
| T19 | `if/else/end` 同一 Exec H3 段 | 允许 |
| T20 | 控制块跨 H3 | 编译失败，不能跨段配对 |
| T21 | 以超长 Knowledge 区刷叙述比例 | 比率不变化 |
| T22 | GFM 表格数据体很长 | 不当作叙述刷分 |
| T23 | ≤4 条语句的简短函数 | 默认不硬拦截叙述比例 |
| T24 | CJK/emoji/BOM/多字节 span | 行列/byte 区间准确 |
| T25 | 文本 `1.` 但 AST 非列表 | 不当作分支项 |
| T26 | `- [ ]` Task list | 不误判任务状态是执行条件 |
| T27 | `--fix` 改变列表嵌套 | 拒绝写回 |
| T28 | 编译失败导致 Analysis 不可用 | `analysis_incomplete` 不造数据 |
| T29 | 多模块与导入 | 函数与源文件归属正确 |
| T30 | 冻结二进制安装外部 Tool | 不修改 Marqdo 核心源码 |
| T31 | 替换单条规则不重编译 CLI | 新 Lint 规则有效 |
| T32 | 旧版没有关键字的 `1.` 分支 | 绝不被新 Lint 当作新版可执行语法 |

---

## 11. PR 实施计划与完成标准

| 阶段 | 工作内容 | 退出条件 |
|---|---|---|
| PR-00 | 冻结理念与好/坏示例，旧版/新版对照 | 独立阅读后即可理解「列表项直承控制头」 |
| PR-01 | Source + AST + Analysis 输入模型 | UTF-8、span、schema 版本和错误降级测试全绿 |
| PR-02 | ReadableControlTree 与分支/循环映射 | 精确报告一项包全分支、错误嵌套等 |
| PR-03 | Narrative Ratio 与函数说明规则 | 计数定义公开、中文/英文测试可重现 |
| PR-04 | Human/JSON/Config/Tool v1 | 冻结 CLI 上通过 `marqdo lint` 调用 |
| PR-05 | 安全自动修复与文档 | 不修改任何不确定的运行语义 |
| PR-06 | Math/Agent/网络两个以上外部项目验证 | 记录误报和真实阅读反馈，发布 v0.1.0 |

**Definition of Done：**

- 不引入另一套解释器或旧版兼容语义。
- 不改 Marqdo CLI 才能新增 Lint 规则。
- 能够从 AST + Analysis 验证分支与列表项的一对一关联，不能只扫 `1.`。
- 推荐 `@exec` 内自然语言，不要求用 Knowledge 包住普通解释。
- 规则具有稳定 ID、为什么损害阅读、如何修复及真实正反例。
- Narrative Ratio 是可配置、可复现的风格度量，不是内容真实性证明。
- 所有推荐格式化操作先证明 AST/IR 不变；涉及列表、标题和控制载体的迁移默认人工完成。
- 保存真正的 Markdown 渲染态 Review Fixture，验证阅读效果，而不是只看源码或 CI 分数。
- 至少两个独立应用仓库在同一冻结二进制上通过，并提交运行/诊断记录。

---

## 12. 参考来源

**当前语言语义（固定审阅 SHA）：**

- [Marqdo AST→Program Mapping](https://github.com/cflmy/marqdo-cli/blob/f7a5a7b0163bf5229ed09adfffd892f9899e6667/spec/mapping.md)：列表与引用块只是容器，真正的控制流由关键字决定。
- [Markdown Profile](https://github.com/cflmy/marqdo-cli/blob/f7a5a7b0163bf5229ed09adfffd892f9899e6667/spec/markdown-profile.md)：冻结 AST、UTF-8 source span 和列表嵌套。
- [Frontend mapping](https://github.com/cflmy/marqdo-cli/blob/f7a5a7b0163bf5229ed09adfffd892f9899e6667/crates/marqdo-frontend/src/map.rs)：从 Markdown 容器中提取 `Code/Strong/Emph` 并编译分支、循环。
- [Analysis revision 3](https://github.com/cflmy/marqdo-cli/blob/v3.0.0-rc.4/spec/analysis.md)：静态 IR、source、document、units 及位置数据。
- [CLI Tool revision 1](https://github.com/cflmy/marqdo-cli/blob/v3.0.0-rc.4/spec/cli-tool.md)：外部工具注册。

**旧版作者风格（借鉴而非执行依据）：**

- [旧版 v0.3 Markup Mapping](https://github.com/cflmy/marqdo/blob/1c55baabd570e18b9da8f9057cef2f848e176690/doc/design/markdown-mapping-v0.3.md)：有序分支、无序循环、粗体执行、斜体返回、叙述统一的历史设计。
- [旧版分支样例](https://github.com/cflmy/marqdo/blob/1c55baabd570e18b9da8f9057cef2f848e176690/tests/structure/branch.mq.md)：编号项本身承载分支条件。
- [旧版循环样例](https://github.com/cflmy/marqdo/blob/1c55baabd570e18b9da8f9057cef2f848e176690/tests/structure/loop.mq.md)：项目符号与循环体对齐。
- [旧版叙述比例建议](https://github.com/cflmy/marqdo/blob/1c55baabd570e18b9da8f9057cef2f848e176690/lib/lint/narrative.mq.md)：50% 叙述阈值的历史动机；新版独立定义统计规则。

> **最终原则：用 Markdown 让人一眼看见实际控制结构，用关键字让机器精确执行。两者不再强制绑定，却仍应在优秀的 Marqdo 文档中相互映照。**
