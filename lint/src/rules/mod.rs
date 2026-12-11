mod control;
mod documentation;
mod structure;
mod supplemental;

pub(crate) use control::check_aligned;
pub use control::{check_document, check_function};
pub use documentation::{check_documentation, check_function_documentation};
pub use structure::{check_document_structure, check_project};
pub use supplemental::{check_ast_document, check_entry_without_analysis, check_heading_boundary};

pub(crate) use supplemental::{check_entry_for_heading, check_supplemental_function};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixSafety {
    Manual,
    SafeOnly,
    NotApplicable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RuleSpec {
    pub id: &'static str,
    pub default_severity: Severity,
    pub summary: &'static str,
    pub reason: &'static str,
    pub suggestion: &'static str,
    pub evidence: &'static str,
    pub fix_safety: FixSafety,
}

macro_rules! rule {
    ($id:literal, $severity:ident, $summary:literal, $reason:literal, $suggestion:literal, $evidence:literal, $fix:ident) => {
        RuleSpec {
            id: $id,
            default_severity: Severity::$severity,
            summary: $summary,
            reason: $reason,
            suggestion: $suggestion,
            evidence: $evidence,
            fix_safety: FixSafety::$fix,
        }
    };
}

pub const CATALOG: &[RuleSpec] = &[
    rule!(
        "MQD-DOC-001",
        Warning,
        "公开函数缺少入口目的说明",
        "读者无法在语句开始前确认函数目标。",
        "在首个执行载体前说明函数做什么及产生什么结果。",
        "Exec H2 与首个执行载体之间的普通文本节点。",
        Manual
    ),
    rule!(
        "MQD-DOC-002",
        Info,
        "缺少结果或异常边界说明",
        "读者难以确认返回单位、失败结果或不可用情形。",
        "在返回语句附近说明结果与限制。",
        "函数末尾 Exec 段的普通叙述和 return 节点。",
        Manual
    ),
    rule!(
        "MQD-DOC-003",
        Warning,
        "复杂函数叙述比例低于阈值",
        "执行载荷缺少必要叙述，阅读负担过高。",
        "解释关键控制和设计理由，不堆砌空洞文字。",
        "函数 Exec 段的 N/E 代码点计数及语句规模。",
        Manual
    ),
    rule!(
        "MQD-DOC-004",
        Info,
        "长函数章节组织不合适",
        "长函数缺少业务阶段，或章节过碎影响连续阅读。",
        "按自然业务阶段组织 H3+ 阅读章节。",
        "函数语句规模和 Exec H3+ 分段分布。",
        Manual
    ),
    rule!(
        "MQD-BRANCH-001",
        Warning,
        "一个列表项包含多个同组分支头",
        "读者看不到互相对等的分支臂。",
        "把 if、各个 else if 和 else 分别放入同一有序列表的相邻兄弟项。",
        "Analysis 分支臂及共享 Markdown Item 的头部载体。",
        Manual
    ),
    rule!(
        "MQD-BRANCH-002",
        Warning,
        "分支头不在有序列表项开头",
        "视觉分支与实际执行分支不一致。",
        "让每个 if、else if、else 成为对应有序项的首个执行载体。",
        "Analysis 分支臂、最近 Item 和项内首个载体。",
        Manual
    ),
    rule!(
        "MQD-BRANCH-003",
        Warning,
        "分支臂不属于同一列表的相邻项",
        "读者无法把条件臂与默认臂作为一组扫描。",
        "将同组分支臂按源码顺序放入同一有序列表的相邻兄弟 Item。",
        "已关联的分支臂载体及其 List 祖先。",
        Manual
    ),
    rule!(
        "MQD-BRANCH-004",
        Info,
        "非平凡分支缺少说明",
        "条件表达式本身不能解释业务意义。",
        "在分支项头后说明判断意义和该臂作用。",
        "分支 Item 中控制载体之外的普通叙述。",
        Manual
    ),
    rule!(
        "MQD-LOOP-001",
        Warning,
        "循环头不在无序列表项开头",
        "读者看不到循环体的视觉边界。",
        "让 while 成为无序列表项的首个执行载体。",
        "Analysis 循环、最近 Item、List ordered 属性及首个载体。",
        Manual
    ),
    rule!(
        "MQD-LOOP-002",
        Info,
        "循环缺少处理或终止说明",
        "读者需要自行推断每轮工作和终止条件。",
        "在循环项附近说明处理对象与终止方式。",
        "循环 Item 的普通叙述与 Loop 条件。",
        Manual
    ),
    rule!(
        "MQD-LOOP-003",
        Warning,
        "执行嵌套与列表嵌套不一致",
        "视觉层级会误导实际控制范围。",
        "按真实 AST 调整嵌套项，使控制体属于对应容器。",
        "语义父体、最近循环目标与 Markdown 容器祖先链对照。",
        Manual
    ),
    rule!(
        "MQD-CTRL-001",
        Warning,
        "end 与控制块视觉边界脱节",
        "读者难以判断控制块在哪里关闭。",
        "把分支 end 放在列表后，把循环 end 放在对应循环项末尾。",
        "唯一匹配的 end 载体及其控制节点和 Item 祖先。",
        Manual
    ),
    rule!(
        "MQD-PROSE-001",
        Warning,
        "解释文字混入意外执行载体",
        "粗体、斜体和行内代码在 Exec 中可能执行而非强调。",
        "改成普通叙述，或把富文本移到 Knowledge。",
        "Exec AST 载体、周边叙述及核心载荷诊断。",
        Manual
    ),
    rule!(
        "MQD-PROSE-002",
        Info,
        "显式副作用缺少临近说明",
        "读者无法确认授权、失败情形和后果。",
        "在副作用载体附近说明效果与约束。",
        "Analysis 可证明的调用绑定或内存写入及邻近叙述。",
        Manual
    ),
    rule!(
        "MQD-PARAM-001",
        Info,
        "公开输入缺少含义或约束",
        "调用者难以确认参数单位、范围和用途。",
        "在签名前后解释公开输入。",
        "显式 params 与相邻普通叙述的确定性覆盖检查。",
        Manual
    ),
    rule!(
        "MQD-STYLE-001",
        Info,
        "执行载体不符合推荐视觉约定",
        "一致的载体风格有助于扫描控制、赋值和返回。",
        "以行内代码标记控制头、end、break 和 continue，以斜体标记 return，以粗体标记普通赋值。",
        "载体 AST 类型与已确认的语句类型。",
        Manual
    ),
    rule!(
        "MQD-KNOW-001",
        Warning,
        "Knowledge/Exec 切分破坏连续阅读",
        "过度切分会割裂说明，跨段控制则无法正确闭合。",
        "简单说明留在 Exec；控制块在同一 heading 段闭合。",
        "heading 模式序列及核心控制边界诊断。",
        Manual
    ),
    rule!(
        "MQD-LINK-001",
        Error,
        "引用目标缺失、歧义、无效或越界",
        "读者无法到达所声明的目标，或目标不唯一。",
        "修正引用地址或目标，歧义时不要任选第一个候选。",
        "Analysis references[].state 为 missing/ambiguous/invalid/outside_scope。",
        Manual
    ),
    rule!(
        "MQD-LINK-002",
        Info,
        "本地引用未在当前范围核验",
        "普通 Analysis 只验证已加载模块，未加载不等于断链。",
        "需要核验时显式运行 check --refs 或加载对应模块。",
        "Analysis references[].state 为 not_loaded。",
        Manual
    ),
    rule!(
        "MQD-LINK-003",
        Info,
        "外部引用未联网核验",
        "Lint 不访问网络，外部 URI 只作信息提示。",
        "如需确认外部目标，请在文档评审中人工检查。",
        "Analysis references[].state 为 external。",
        Manual
    ),
    rule!(
        "MQD-CALL-001",
        Info,
        "调用目标未静态绑定",
        "动态调用或无法静态绑定的目标不影响 Analysis 的有效性。",
        "当调用是公开接口时，补充说明其目标和约束。",
        "Analysis calls[].state 为 unresolved 及 reason。",
        Manual
    ),
    rule!(
        "MQD-ENTRY-001",
        Info,
        "项目级入口不是 index.mq.md",
        "读者与 AI 代理需要一个稳定的项目入口位置。",
        "为多模块项目保留根 index.mq.md 作为导航入口；单文件文稿不受此约定约束。",
        "Analysis project.entry_module_id 的 relative_path（identity_kind=manifest 或多模块）。",
        Manual
    ),
    rule!(
        "MQD-STRUCT-001",
        Info,
        "同名标题出现在多个作用域",
        "语言允许不同父级下重名，但裸锚点与跨文档引用会变得不明确。",
        "使用唯一标题名，或让跨文档引用使用完整 unit path/id 而不是裸锚点。",
        "Analysis units[].name/path/heading_span（同作用域名由 CLI 硬错误拦截）。",
        Manual
    ),
    rule!(
        "MQD-REL-001",
        Info,
        "链接指向未 import 的模块",
        "链接是静态引用，不会加载、import 或执行目标模块。",
        "若需要执行目标，使用显式 YAML front matter import；否则保留为纯阅读链接。",
        "Analysis references[].state/target_module 与 imports[].resolved 的关系差集。",
        Manual
    ),
    rule!(
        "MQD-STRUCT-002",
        Info,
        "标题层级跳级",
        "跳级标题会削弱目录层级与 section 归属的可读性。",
        "按父标题的下一级书写子标题，或把内容移到正确的层级。",
        "Analysis units[].level 与 parent_id 的父子关系。",
        Manual
    ),
    rule!(
        "MQD-NAV-001",
        Info,
        "入口 import 的模块缺少导航链接",
        "入口文件导入了模块，但正文没有到该模块的 Markdown 链接，读者难以从入口继续导航。",
        "在入口正文添加指向导入模块的链接，或移除未用于导航的 import。",
        "Analysis relative_path、imports[].resolved 与 references[].target_module 的差集。",
        Manual
    ),
    rule!(
        "MQD-REL-002",
        Info,
        "import 未被 calls/references 使用",
        "显式 import 会加载模块，但没有任何调用或链接依赖它，读者难以判断其用途。",
        "移除未使用的 import，或在正文/调用中显式使用它并说明理由。",
        "Analysis imports[].resolved 与 calls[].target/references[].target_module 的差集。",
        Manual
    ),
    rule!(
        "MQD-SAFETY-001",
        Error,
        "自动修复无法证明语义等价",
        "不确定的写回可能改变程序行为。",
        "拒绝写回并按人工建议修改。",
        "修复前后规范化 AST、载荷序列和 Analysis 指纹比较。",
        NotApplicable
    ),
];

pub fn find(id: &str) -> Option<&'static RuleSpec> {
    CATALOG.iter().find(|rule| rule.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn catalog_has_stable_unique_ids() {
        let ids: BTreeSet<_> = CATALOG.iter().map(|rule| rule.id).collect();
        assert_eq!(CATALOG.len(), 28);
        assert_eq!(ids.len(), CATALOG.len());
        assert!(ids.contains("MQD-BRANCH-001"));
        assert!(ids.contains("MQD-SAFETY-001"));
        assert!(ids.contains("MQD-LINK-001"));
        assert!(ids.contains("MQD-CALL-001"));
        assert!(ids.contains("MQD-ENTRY-001"));
        assert!(ids.contains("MQD-STRUCT-001"));
        assert!(ids.contains("MQD-REL-001"));
        assert!(ids.contains("MQD-STRUCT-002"));
        assert!(ids.contains("MQD-REL-002"));
        assert!(ids.contains("MQD-NAV-001"));
    }
}
