//! Assignment targets, computed keys and argument evaluation.
use super::*;

impl Generator<'_> {
    pub(super) fn member(&mut self, member: &MemberExpression) -> Result {
        self.member_at(member, member.span())
    }
    pub(super) fn member_at(&mut self, member: &MemberExpression, span: Span) -> Result {
        let old = self.span;
        self.span = span;
        #[cfg(feature = "annexb")]
        if self
            .call_targets
            .contains(&(member.object().span().end as usize))
        {
            self.expr(member.object())?;
            self.lit("Invalid left-hand side in assignment");
            self.op(THROW_REFERENCE_ERROR);
            self.span = old;
            return Ok(());
        }
        let is_super = matches!(member.object(), Expression::Super(_));
        if is_super {
            self.reference("[this]", self.span);
            self.op(GET);
        } else {
            self.expr(member.object())?;
        }
        match member {
            MemberExpression::StaticMemberExpression(m) => self.lit(m.property.name.as_str()),
            MemberExpression::ComputedMemberExpression(m) => self.expr(&m.expression)?,
            MemberExpression::PrivateFieldExpression(m) => {
                let span = self.span;
                self.span = m.field.span;
                self.reference(format!("[#{}]", m.field.name).as_str(), self.span);
                self.op(GET);
                self.span = span;
            }
        }
        if is_super {
            self.op(MAKE_SUPER_REFERENCE);
        }
        self.span = old;
        Ok(())
    }
    pub(super) fn left(&mut self, target: &SimpleAssignmentTarget) -> Result<bool> {
        self.left_at(target, target.span())
    }
    pub(super) fn left_at(&mut self, target: &SimpleAssignmentTarget, span: Span) -> Result<bool> {
        if let SimpleAssignmentTarget::AssignmentTargetIdentifier(id) = target {
            self.reference(id.name.as_str(), span);
            Ok(true)
        } else {
            self.member_at(
                target
                    .as_member_expression()
                    .ok_or_else(|| unsupported(target, "assignment target"))?,
                span,
            )?;
            Ok(false)
        }
    }
    pub(super) fn key(&mut self, key: &PropertyKey) -> Result {
        match key {
            PropertyKey::StaticIdentifier(n) => self.lit(n.name.as_str()),
            PropertyKey::StaticStringLiteral(n) => {
                self.lit(Literal::String(n.value.encode_utf16().collect()))
            }
            PropertyKey::StaticNumericLiteral(n) => self.lit(n.value.to_js_string().as_str()),
            PropertyKey::StaticBigIntLiteral(n) => self.lit(n.value.as_str()),
            PropertyKey::PrivateIdentifier(_) => return Err(unsupported(key, "private property")),
            expr => {
                self.expr(expr.to_expression())?;
                self.op(TO_PROPERTY_KEY);
            }
        }
        Ok(())
    }
    pub(super) fn element(
        &mut self,
        expr: &Expression,
        index: usize,
        after_spread: bool,
    ) -> Result {
        if after_spread {
            self.op(DUPLICATE);
            self.lit("length");
            self.op(GET);
        } else {
            self.int(index as i32);
        }
        self.expr(expr)?;
        self.op(DEFINE_KEEP_CTX);
        Ok(())
    }
    pub(super) fn arguments(&mut self, args: &[Argument]) -> Result {
        let spread = args.iter().any(|a| matches!(a, Argument::SpreadElement(_)));
        let mut after = false;
        if spread {
            self.op(ARRAY_LITERAL);
        }
        for (i, arg) in args.iter().enumerate() {
            if let Argument::SpreadElement(s) = arg {
                self.expr(&s.argument)?;
                self.op(ARRAY_SPREAD);
                after = true;
            } else if spread {
                self.element(arg.to_expression(), i, after)?;
            } else {
                self.expr(arg.to_expression())?;
            }
        }
        if spread {
            self.op(EXPAND_ARGUMENT_ARRAY);
        } else {
            self.int(args.len() as i32);
        }
        Ok(())
    }
    pub(super) fn target_access(
        &self,
        target: &SimpleAssignmentTarget,
    ) -> Option<(i32, i32, bool)> {
        if let SimpleAssignmentTarget::AssignmentTargetIdentifier(id) = target {
            self.access(id.name.as_str())
        } else {
            None
        }
    }
    fn assignment_left(
        &mut self,
        a: &AssignmentExpression,
        target: &SimpleAssignmentTarget,
    ) -> Result<bool> {
        if a.span.start != target.span().start {
            let span = self.source.assignment_target(
                a.span.start,
                a.right.span().start,
                a.operator.as_str(),
            );
            return self.left_at(target, span);
        }
        self.left(target)
    }
    pub(super) fn assignment(&mut self, a: &AssignmentExpression) -> Result {
        use oxc_syntax::operator::AssignmentOperator::*;
        let Some(target) = a.left.as_simple_assignment_target() else {
            return self.assign_pattern(&a.left, true, |g| g.expr(&a.right));
        };
        #[cfg(feature = "annexb")]
        if let Some(m) = target.as_member_expression() {
            if self
                .call_targets
                .contains(&(m.object().span().end as usize))
            {
                self.expr(m.object())?;
                self.lit("Invalid left-hand side in assignment");
                self.op(THROW_REFERENCE_ERROR);
                return Ok(());
            }
        }
        let name = if let SimpleAssignmentTarget::AssignmentTargetIdentifier(id) = target {
            Some(id.name.as_str())
        } else {
            None
        };
        if matches!(a.operator, LogicalAnd | LogicalOr | LogicalNullish) {
            let skip = self.out.label();
            let end = self.out.label();
            let id = self.assignment_left(a, target)?;
            self.op(if id {
                RESOLVE_SCOPE_GET_VALUE
            } else {
                GET_KEEP_CTX
            });
            self.offset(skip);
            self.op(DUPLICATE_SECOND);
            if a.operator == LogicalNullish {
                self.op(IS_NULLISH);
            }
            self.op(if a.operator == LogicalOr {
                JUMP_IF
            } else {
                JUMP_IF_NOT
            });
            self.op(POP);
            if let Some(n) = name {
                self.named(&a.right, n)?;
            } else {
                self.expr(&a.right)?;
            }
            self.op(SET);
            self.offset(end);
            self.op(JUMP);
            self.out.bind(skip);
            for op in [SWAP, POP, SWAP, POP] {
                self.op(op);
            }
            self.out.bind(end);
            return Ok(());
        }
        let access = self.target_access(target);
        let direct = match a.operator {
            Assign => Some(SET),
            Addition => Some(B_PLUS_EQUAL),
            Subtraction => Some(B_MINUS_EQUAL),
            Multiplication => Some(B_ASTERISK_EQUAL),
            Division => Some(B_SLASH_EQUAL),
            ShiftRightZeroFill => Some(B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL),
            _ => None,
        };
        if let Some(slot) = access {
            if a.operator != Assign {
                self.slot(slot);
                self.op(match (slot.2, direct.is_some()) {
                    (true, true) => GET_STATIC_UNCHECKED_KEEP_CTX,
                    (true, false) => GET_STATIC_UNCHECKED,
                    (false, true) => GET_STATIC_KEEP_CTX,
                    (false, false) => GET_STATIC,
                });
            }
        } else {
            let id = self.assignment_left(a, target)?;
            if a.operator == Assign {
                if id {
                    self.op(RESOLVE_SCOPE);
                }
            } else {
                self.op(if id {
                    RESOLVE_SCOPE_GET_VALUE
                } else {
                    GET_KEEP_CTX
                });
            }
        }
        if let (Assign, Some(n)) = (
            a.operator,
            name.filter(|_| a.span.start == target.span().start),
        ) {
            self.named(&a.right, n)?;
        } else {
            self.expr(&a.right)?;
        }
        if let Some(code) = direct.filter(|&c| c != SET) {
            self.op(if let Some(slot) = access {
                static_variant(code, slot.2)
            } else {
                code
            });
        } else {
            if direct.is_none() {
                self.op(match a.operator {
                    Remainder => B_PERCENT,
                    BitwiseAnd => B_AMPERSAND,
                    BitwiseOR => B_BAR,
                    BitwiseXOR => B_CARET,
                    ShiftLeft => B_LESS_THAN_LESS_THAN,
                    ShiftRight => B_GREATER_THAN_GREATER_THAN,
                    Exponential => B_ASTERISK_ASTERISK,
                    _ => unreachable!(),
                });
            }
            if let Some(slot) = access {
                self.slot(slot);
                self.op(if slot.2 {
                    SET_STATIC_UNCHECKED
                } else {
                    SET_STATIC
                });
            } else {
                self.op(SET);
            }
        }
        Ok(())
    }
}
