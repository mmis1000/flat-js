use super::*;

#[derive(Clone, Copy)]
pub(super) enum ChainUse {
    Value,
    Delete,
    Call,
}

type Exits = Vec<(Label, usize)>;

impl Generator<'_> {
    pub(super) fn chain(&mut self, chain: &ChainExpression, mode: ChainUse) -> Result {
        let mut exits = vec![];
        match &chain.expression {
            ChainElement::CallExpression(call) => self.chain_call(call, &mut exits)?,
            other => {
                self.chain_left(other.to_member_expression(), &mut exits)?;
                self.op(match mode {
                    ChainUse::Value => GET,
                    ChainUse::Delete => DELETE,
                    ChainUse::Call => GET_KEEP_CTX,
                });
            }
        }
        let end = self.out.label();
        self.offset(end);
        self.op(JUMP);
        for (label, n) in exits {
            self.out.bind(label);
            for _ in 0..n {
                self.op(POP);
            }
            match mode {
                ChainUse::Value => self.op(UNDEFINED_LITERAL),
                ChainUse::Call => {
                    for _ in 0..3 {
                        self.op(UNDEFINED_LITERAL);
                    }
                }
                ChainUse::Delete => self.lit(Literal::Boolean(true)),
            }
            self.offset(end);
            self.op(JUMP);
        }
        self.out.bind(end);
        Ok(())
    }
    fn short_circuit(&mut self, exits: &mut Exits, n: usize) {
        let label = self.out.label();
        exits.push((label, n));
        self.offset(label);
        self.op(DUPLICATE_SECOND);
        self.op(IS_NULLISH);
        self.op(JUMP_IF);
    }
    fn chain_left(&mut self, m: &MemberExpression, exits: &mut Exits) -> Result {
        if matches!(m.object(), Expression::Super(_)) {
            return self.member(m);
        }
        self.chain_value(m.object(), exits)?;
        if m.optional() {
            self.short_circuit(exits, 1);
        }
        match m {
            MemberExpression::StaticMemberExpression(n) => self.lit(n.property.name.as_str()),
            MemberExpression::ComputedMemberExpression(n) => self.expr(&n.expression)?,
            MemberExpression::PrivateFieldExpression(n) => {
                let old = self.span;
                self.span = n.field.span;
                self.reference(format!("[#{}]", n.field.name).as_str(), self.span);
                self.op(GET);
                self.span = old;
            }
        }
        Ok(())
    }
    fn chain_value(&mut self, e: &Expression, exits: &mut Exits) -> Result {
        if !contains_optional(e) {
            return self.expr(e);
        }
        if let Some(m) = e.as_member_expression() {
            self.chain_left(m, exits)?;
            self.op(GET);
        } else if let Expression::CallExpression(c) = e {
            self.chain_call(c, exits)?;
        }
        Ok(())
    }
    fn chain_call(&mut self, call: &CallExpression, exits: &mut Exits) -> Result {
        let code = if contains_optional(&call.callee) {
            if let Some(m) = call.callee.as_member_expression() {
                self.chain_left(m, exits)?;
                self.op(GET_KEEP_CTX);
                CALL_RESOLVED
            } else {
                self.chain_value(&call.callee, exits)?;
                CALL_VALUE
            }
        } else {
            self.callee(&call.callee, false)?
        };
        if call.optional {
            self.short_circuit(exits, if code == CALL_RESOLVED { 3 } else { 1 });
        }
        self.arguments(&call.arguments)?;
        self.op(code);
        Ok(())
    }
    pub(super) fn callee(&mut self, expr: &Expression, direct: bool) -> Result<i32> {
        use Expression::*;
        let callee = expr.without_parentheses();
        if let Identifier(id) = callee {
            if id.name == "eval" || self.access(id.name.as_str()).is_none() {
                self.reference(id.name.as_str(), id.span);
                self.op(
                    if self.with_depth > 0 || self.outer_with || self.options.runtime_eval {
                        RESOLVE_SCOPE_GET_VALUE
                    } else {
                        GET_KEEP_CTX
                    },
                );
                return Ok(if direct && id.name == "eval" {
                    CALL_AS_EVAL_RESOLVED
                } else {
                    CALL_RESOLVED
                });
            }
        }
        if let Some(m) = callee.as_member_expression() {
            self.member(m)?;
            self.op(GET_KEEP_CTX);
            return Ok(CALL_RESOLVED);
        }
        if let ChainExpression(c) = callee {
            if c.expression.as_member_expression().is_some() {
                self.chain(c, ChainUse::Call)?;
                return Ok(CALL_RESOLVED);
            }
        }
        self.expr(expr)?;
        Ok(CALL_VALUE)
    }
}

fn contains_optional(e: &Expression) -> bool {
    if let Some(m) = e.as_member_expression() {
        m.optional() || contains_optional(m.object())
    } else if let Expression::CallExpression(c) = e {
        c.optional || contains_optional(&c.callee)
    } else {
        false
    }
}
