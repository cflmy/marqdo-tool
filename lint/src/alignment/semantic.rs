use std::collections::HashSet;

use serde_json::Value;

use crate::model::{body, node_span, span_value, NodeId, Statement, StatementKind};

use super::{
    at,
    source::{LocatedCarrier, SourceIndex},
    ArmRole, BodyOwner, BodyStatement, ControlKind, JumpKind, JumpLayout, ReadableControlTree,
};

pub(super) fn align(
    body: &[Value],
    source: &SourceIndex<'_>,
    tree: &mut ReadableControlTree,
) -> Result<(), String> {
    let mut matcher = Matcher {
        source,
        tree,
        matched: HashSet::new(),
    };
    matcher.align_body(body, None, None)?;
    if let Some(control) = matcher
        .tree
        .controls
        .iter()
        .find(|control| control.semantic_span.is_none())
    {
        return Err(at(control.opener.span, "控制头没有对应的 Analysis 语句"));
    }
    if let Some(jump) = source
        .jumps
        .iter()
        .find(|carrier| !matcher.matched.contains(&carrier.node))
    {
        return Err(at(jump.span, "循环跳转没有对应的 Analysis 语句"));
    }
    Ok(())
}

struct Matcher<'a, 'source> {
    source: &'a SourceIndex<'source>,
    tree: &'a mut ReadableControlTree,
    matched: HashSet<NodeId>,
}

impl<'a, 'source> Matcher<'a, 'source> {
    fn align_body(
        &mut self,
        nodes: &[Value],
        owner: Option<BodyOwner>,
        nearest_loop: Option<usize>,
    ) -> Result<(), String> {
        let mut previous = None;
        for node in nodes {
            let statement = Statement::read(node)?;
            let located = self.locate(statement)?;
            let carrier = located.carrier;
            if located.owner != owner {
                return Err(at(carrier.span, "源载体所属语句体与 Analysis 不一致"));
            }
            if previous.is_some_and(|last| last >= carrier.span.start)
                || !self.matched.insert(carrier.node)
            {
                return Err(at(carrier.span, "Analysis 语句关联重复或顺序不一致"));
            }
            previous = Some(carrier.span.start);
            if let Some(owner) = owner {
                let control = &mut self.tree.controls[owner.control];
                let body = match owner.arm {
                    Some(arm) => &mut control.arms[arm].body,
                    None => &mut control.body,
                };
                body.push(BodyStatement {
                    kind: statement.kind,
                    carrier: carrier.clone(),
                });
            }
            match statement.kind {
                StatementKind::Branch => {
                    let index = located.control.expect("matched branch header");
                    self.tree.controls[index].semantic_span = Some(statement.span);
                    self.align_arms(index, node, nearest_loop)?;
                }
                StatementKind::Loop => {
                    let index = located.control.expect("matched loop header");
                    self.tree.controls[index].semantic_span = Some(statement.span);
                    let children =
                        body(node).ok_or_else(|| at(statement.span, "loop 缺少 body"))?;
                    self.align_body(
                        children,
                        Some(BodyOwner {
                            control: index,
                            arm: None,
                        }),
                        Some(index),
                    )?;
                }
                StatementKind::Break | StatementKind::Continue => {
                    let (Some(parent), Some(target_loop), Some(kind)) =
                        (owner, nearest_loop, located.jump)
                    else {
                        return Err(at(carrier.span, "循环跳转缺少最近的循环目标"));
                    };
                    if carrier.heading != Some(self.tree.controls[target_loop].heading) {
                        return Err(at(carrier.span, "循环跳转与目标循环跨 heading 段"));
                    }
                    self.tree.jumps.push(JumpLayout {
                        kind,
                        carrier: carrier.clone(),
                        parent,
                        target_loop,
                    });
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn locate(&self, statement: Statement<'_>) -> Result<&'a LocatedCarrier<'source>, String> {
        let kind = statement.kind;
        let condition_span = match kind {
            StatementKind::Branch => span_value(&statement.value["arms"][0]["condition_span"]),
            StatementKind::Loop => span_value(&statement.value["condition_span"]),
            _ => None,
        };
        let index = self.source;
        let eligible = |located: &&LocatedCarrier<'_>| match kind {
            StatementKind::Branch => located
                .control
                .is_some_and(|control| self.tree.controls[control].kind == ControlKind::Branch),
            StatementKind::Loop => located
                .control
                .is_some_and(|control| self.tree.controls[control].kind == ControlKind::Loop),
            StatementKind::Break => located.jump == Some(JumpKind::Break),
            StatementKind::Continue => located.jump == Some(JumpKind::Continue),
            _ => located.ordinary,
        };
        let primary = index.at(statement.span).filter(eligible);
        let condition = condition_span
            .filter(|span| *span != statement.span)
            .and_then(|span| index.at(span))
            .filter(eligible);
        match (primary, condition) {
            (Some(located), None) | (None, Some(located)) => Ok(located),
            _ => Err(at(
                statement.span,
                &format!("{kind:?} 无法唯一对应本函数的执行载体"),
            )),
        }
    }

    fn align_arms(
        &mut self,
        index: usize,
        branch: &Value,
        nearest_loop: Option<usize>,
    ) -> Result<(), String> {
        let arms = branch["arms"].as_array().ok_or("branch 缺少 arms")?;
        let control = &self.tree.controls[index];
        let source_arms = &control.arms;
        let omitted_else = source_arms.len() == arms.len() + 1
            && source_arms
                .last()
                .is_some_and(|arm| arm.role == ArmRole::Else)
            && !self.source.nonempty_bodies.contains(&BodyOwner {
                control: index,
                arm: Some(arms.len()),
            });
        if source_arms.len() != arms.len() && !omitted_else {
            return Err(at(control.opener.span, "分支臂数量与 Analysis 不一致"));
        }
        let mut used_spans = HashSet::new();
        for (position, arm) in arms.iter().enumerate() {
            let source_arm = &source_arms[position];
            let carrier = &source_arm.carrier;
            let span =
                node_span(arm).ok_or_else(|| at(carrier.span, "Analysis 分支臂缺少 span"))?;
            let condition = span_value(&arm["condition_span"]);
            if self.source.at(carrier.span).is_none() {
                return Err(at(carrier.span, "源码分支臂无法唯一对应载体"));
            }
            let anchors = [Some(span), condition.filter(|condition| *condition != span)];
            let mut matches = false;
            for anchor in anchors.into_iter().flatten() {
                if !used_spans.insert(anchor) {
                    return Err(at(carrier.span, "Analysis 分支臂 span 重复"));
                }
                matches |= anchor == carrier.span;
            }
            if !matches {
                return Err(at(carrier.span, "Analysis 分支臂与载体的位置或顺序不一致"));
            }
        }
        for (position, arm) in arms.iter().enumerate() {
            self.tree.controls[index].arms[position].analysis_index = Some(position);
            let children = body(arm).ok_or("Analysis 分支臂缺少 body")?;
            let owner = BodyOwner {
                control: index,
                arm: Some(position),
            };
            self.align_body(children, Some(owner), nearest_loop)?;
        }
        Ok(())
    }
}
