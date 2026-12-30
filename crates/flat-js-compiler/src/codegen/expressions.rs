//! Expressions and operators in source evaluation order.
use super::*;

impl Generator<'_> {
    pub(super) fn expr(&mut self, node: &Expression) -> Result {
        use Expression::*;
        let old = self.span;
        self.span = node.span();
        match node {
            NumericLiteral(n) => self.lit(n.value),
            BigIntLiteral(n) => self.lit(Literal::BigInt(n.value.to_string())),
            BooleanLiteral(b) => self.lit(Literal::Boolean(b.value)),
            NullLiteral(_) => self.op(NULL_LITERAL),
            StringLiteral(s) => self.lit(Literal::String(s.value.encode_utf16().collect())),
            ThisExpression(_) => {
                self.reference("[this]", self.span);
                self.op(GET);
            }
            Identifier(id)
                if id.name == "undefined"
                    && !self.analysis.binds_undefined
                    && !self.analysis.scopes[self.root].tainted
                    && self.with_depth == 0
                    && !self.outer_with
                    && !self.options.runtime_eval =>
            {
                self.op(UNDEFINED_LITERAL)
            }
            Identifier(id) => self.get(id.name.as_str(), id.span),
            ClassExpression(c) => self.class_value(c, None, false)?,
            ArrowFunctionExpression(n) => self.define(n.node_id.get(), Some("")),
            FunctionExpression(n) => self.define(
                n.node_id.get(),
                Some(n.id.as_ref().map_or("", |n| n.name.as_str())),
            ),
            ParenthesizedExpression(p) => self.expr(&p.expression)?,
            ImportMeta(_) | NewTarget(_) => {
                let key = if matches!(node, NewTarget(_)) {
                    "[newTarget]"
                } else {
                    "[import.meta]"
                };
                self.reference(key, self.span);
                self.op(GET);
            }
            ImportExpression(n) => {
                let name = match n.phase {
                    Some(ImportPhase::Defer) => "[import.defer]",
                    Some(ImportPhase::Source) => "[import.source]",
                    None => "[import]",
                };
                let end = n.span.start + (name.len() as u32 - 2);
                let span = self.span;
                self.span.end = end;
                self.reference(name, self.span);
                self.op(GET);
                self.span = span;
                self.expr(&n.source)?;
                if let Some(opts) = &n.options {
                    self.expr(opts)?;
                }
                self.int(if n.options.is_some() { 2 } else { 1 });
                self.op(CALL_VALUE);
            }
            AwaitExpression(n) => {
                self.expr(&n.argument)?;
                self.op(AWAIT);
            }
            YieldExpression(n) => {
                if let Some(arg) = &n.argument {
                    self.expr(arg)?;
                } else {
                    self.op(UNDEFINED_LITERAL);
                }
                self.op(if n.delegate { YIELD_STAR } else { YIELD });
                self.op(YIELD_RESUME);
            }
            ChainExpression(c) => self.chain(c, ChainUse::Value)?,
            TaggedTemplateExpression(t) => {
                let code = self.callee(&t.tag, false)?;
                for q in &t.quasi.quasis {
                    let mut units = self.offsets.raw(self.source.text, q.span);
                    let mut cr = false;
                    units.retain_mut(|u| {
                        let skip = cr && *u == 10;
                        cr = *u == 13;
                        if cr {
                            *u = 10;
                        }
                        !skip
                    });
                    self.lit(Literal::String(units));
                }
                for q in &t.quasi.quasis {
                    if let Some(value) = q.value.cooked {
                        self.lit(Literal::String(value.encode_utf16().collect()));
                    } else {
                        self.op(UNDEFINED_LITERAL);
                    }
                }
                self.int(t.quasi.quasis.len() as i32);
                self.op(TEMPLATE_OBJECT);
                for arg in &t.quasi.expressions {
                    self.expr(arg)?;
                }
                self.int(t.quasi.expressions.len() as i32 + 1);
                self.op(code);
            }
            TemplateLiteral(t) => {
                for (i, q) in t.quasis.iter().enumerate() {
                    if i != 0 {
                        self.expr(&t.expressions[i - 1])?;
                        self.op(TO_STRING);
                        self.op(B_PLUS);
                    }
                    let text = q
                        .value
                        .cooked
                        .ok_or_else(|| unsupported(q, "template escape"))?;
                    self.lit(Literal::String(text.encode_utf16().collect()));
                    if i != 0 {
                        self.op(B_PLUS);
                    }
                }
            }
            RegExpLiteral(r) => {
                let raw = r.span.source_text(self.source.text);
                let (pattern, flags) = raw[1..].rsplit_once('/').unwrap();
                let start = r.span.start + 1;
                let span = Span::new(start, start + pattern.len() as u32);
                self.lit(Literal::String(self.offsets.raw(self.source.text, span)));
                self.lit(flags);
                self.op(REGEXP_LITERAL);
            }
            ArrayExpression(a) => {
                self.op(ARRAY_LITERAL);
                let mut after = false;
                for (i, element) in a.elements.iter().enumerate() {
                    match element {
                        ArrayExpressionElement::Elision(_) => {
                            self.op(DUPLICATE);
                            self.lit("length");
                            self.op(GET_KEEP_CTX);
                            self.int(1);
                            self.op(B_PLUS);
                            self.op(SET_KEEP_CTX);
                            self.op(POP);
                        }
                        ArrayExpressionElement::SpreadElement(s) => {
                            self.expr(&s.argument)?;
                            self.op(ARRAY_SPREAD);
                            after = true;
                        }
                        e => self.element(e.to_expression(), i, after)?,
                    }
                }
            }
            ObjectExpression(o) => {
                self.op(OBJECT_LITERAL);
                for entry in &o.properties {
                    match entry {
                        ObjectPropertyKind::SpreadProperty(p) => {
                            self.expr(&p.argument)?;
                            self.op(OBJECT_SPREAD);
                        }
                        ObjectPropertyKind::MethodProperty(p) => {
                            self.key(&p.key)?;
                            self.op(DUPLICATE);
                            self.define(p.value.node_id.get(), None);
                            self.int(1);
                            self.op(match p.kind {
                                ObjectMethodKind::Method => DEFINE_METHOD,
                                ObjectMethodKind::Set => DEFINE_SETTER,
                                ObjectMethodKind::Get => DEFINE_GETTER,
                            });
                        }
                        ObjectPropertyKind::ObjectProperty(p) => {
                            let proto = !p.key.is_expression()
                                && !p.shorthand
                                && p.key.is_specific_static_name("__proto__");
                            if !proto {
                                self.key(&p.key)?;
                            }
                            if matches!(p.value.without_parentheses(), ArrowFunctionExpression(_))
                                || matches!(p.value.without_parentheses(),FunctionExpression(n) if n.id.is_none())
                            {
                                if proto {
                                    self.expr(&p.value)?;
                                } else {
                                    self.op(DUPLICATE);
                                    let id = match p.value.without_parentheses() {
                                        ArrowFunctionExpression(a) => a.node_id.get(),
                                        FunctionExpression(f) => f.node_id.get(),
                                        _ => unreachable!(),
                                    };
                                    self.define(id, None);
                                }
                            } else if let ClassExpression(c) = p.value.without_parentheses() {
                                if !proto && c.id.is_none() {
                                    let name = match &p.key {
                                        PropertyKey::StaticIdentifier(n) => {
                                            Some(n.name.to_string())
                                        }
                                        PropertyKey::StaticStringLiteral(n) => {
                                            n.value.as_str().map(|s| s.to_string())
                                        }
                                        PropertyKey::StaticNumericLiteral(n) => {
                                            Some(n.value.to_js_string())
                                        }
                                        PropertyKey::StaticBigIntLiteral(n) => {
                                            Some(n.value.to_string())
                                        }
                                        _ => None,
                                    };
                                    self.class_value(c, name.as_deref(), p.key.is_expression())?;
                                } else {
                                    self.expr(&p.value)?;
                                }
                            } else {
                                self.expr(&p.value)?;
                            }
                            self.op(if proto {
                                SET_PROTOTYPE_KEEP_CTX
                            } else {
                                DEFINE_KEEP_CTX
                            });
                        }
                    }
                }
            }
            StaticMemberExpression(_) | ComputedMemberExpression(_) | PrivateFieldExpression(_) => {
                self.member(node.to_member_expression())?;
                self.op(GET);
            }
            NewExpression(n) => {
                self.expr(n.callee.without_parentheses())?;
                self.arguments(&n.arguments)?;
                self.op(NEW);
            }
            CallExpression(c) if matches!(c.callee, Super(_)) => {
                self.reference("[this]", self.span);
                self.reference("[newTarget]", self.span);
                self.op(GET);
                self.reference("[super]", self.span);
                self.op(GET);
                self.arguments(&c.arguments)?;
                self.op(SUPER_CALL);
                self.op(SET_INITIALIZED);
            }
            PrivateInExpression(n) => {
                let span = self.span;
                self.span = n.left.span;
                self.reference(format!("[#{}]", n.left.name).as_str(), self.span);
                self.op(GET);
                self.span = span;
                self.expr(&n.right)?;
                self.op(B_IN);
            }
            CallExpression(c) => {
                let code = self.callee(&c.callee, true)?;
                self.arguments(&c.arguments)?;
                self.op(code);
            }
            UpdateExpression(u) => {
                let plus = u.operator == oxc_syntax::operator::UpdateOperator::Increment;
                let code = match (u.prefix, plus) {
                    (true, true) => PREFIX_PLUS_PLUS,
                    (true, false) => PREFIX_MINUS_MINUS,
                    (false, true) => POST_FIX_PLUS_PLUS,
                    (false, false) => POST_FIX_MINUS_MINUS,
                };
                if let Some(a) = self.target_access(&u.argument) {
                    self.slot(a);
                    self.op(static_variant(code, a.2));
                } else {
                    let span = if u.prefix {
                        Span::new(self.source.after(u.span.start + 2), u.span.end)
                    } else {
                        Span::new(u.span.start, self.source.before(u.span.end - 2))
                    };
                    let id = self.left_at(&u.argument, span)?;
                    if id && (self.with_depth > 0 || self.outer_with) {
                        self.op(RESOLVE_SCOPE);
                    }
                    self.op(code);
                }
            }
            AssignmentExpression(a) => self.assignment(a)?,
            BinaryExpression(b) => {
                self.expr(&b.left)?;
                self.expr(&b.right)?;
                self.op(binary(b.operator));
            }
            LogicalExpression(b) => {
                let end = self.out.label();
                if b.operator == LogicalOperator::Coalesce {
                    self.expr(&b.left)?;
                    self.offset(end);
                    self.op(DUPLICATE_SECOND);
                    self.op(IS_NULLISH);
                    self.op(JUMP_IF_NOT);
                } else {
                    self.offset(end);
                    self.expr(&b.left)?;
                    self.op(if b.operator == LogicalOperator::Or {
                        JUMP_IF_AND_KEEP
                    } else {
                        JUMP_IF_NOT_AND_KEEP
                    });
                }
                self.op(POP);
                self.expr(&b.right)?;
                self.out.bind(end);
            }
            ConditionalExpression(b) => {
                let no = self.out.label();
                let end = self.out.label();
                self.offset(no);
                self.expr(&b.test)?;
                self.op(JUMP_IF_NOT);
                self.expr(&b.consequent)?;
                self.offset(end);
                self.op(JUMP);
                self.out.bind(no);
                self.expr(&b.alternate)?;
                self.out.bind(end);
            }
            SequenceExpression(seq) => {
                for (i, expr) in seq.expressions.iter().enumerate() {
                    if i > 0 {
                        self.span.end = expr.span().end;
                        self.op(POP);
                    }
                    self.expr(expr)?;
                }
            }
            UnaryExpression(u) => {
                use UnaryOperator::*;
                match (u.operator, &u.argument) {
                    (UnaryPlus, NumericLiteral(n)) => self.lit(n.value),
                    (UnaryNegation, NumericLiteral(n)) => self.lit(-n.value),
                    (Typeof, _) if matches!(u.argument.without_parentheses(), Identifier(_)) => {
                        let Identifier(id) = u.argument.without_parentheses() else {
                            unreachable!()
                        };
                        if let Some(a) = self.access(id.name.as_str()) {
                            self.slot(a);
                            self.op(if a.2 {
                                TYPEOF_STATIC_REFERENCE_UNCHECKED
                            } else {
                                TYPEOF_STATIC_REFERENCE
                            });
                        } else {
                            self.reference(id.name.as_str(), self.span);
                            self.op(TYPEOF_REFERENCE);
                        }
                    }
                    (Delete, _) => {
                        let arg = u.argument.without_parentheses();
                        if let ChainExpression(c) = arg {
                            if c.expression.as_member_expression().is_some() {
                                self.chain(c, ChainUse::Delete)?;
                            } else {
                                self.expr(arg)?;
                                self.op(POP);
                                self.lit(Literal::Boolean(true));
                            }
                        } else if let Identifier(id) = arg {
                            self.reference(id.name.as_str(), u.argument.span());
                            self.op(DELETE);
                        } else if let Some(m) = arg.as_member_expression() {
                            self.member_at(m, u.argument.span())?;
                            self.op(DELETE);
                        } else {
                            self.expr(&u.argument)?;
                            self.op(POP);
                            self.lit(Literal::Boolean(true));
                        }
                    }
                    _ => {
                        self.expr(&u.argument)?;
                        let code = match u.operator {
                            UnaryPlus => PREFIX_UNARY_PLUS,
                            UnaryNegation => PREFIX_UNARY_MINUS,
                            LogicalNot => PREFIX_EXCLAMATION,
                            BitwiseNot => PREFIX_TILDE,
                            Typeof => TYPEOF,
                            Void => {
                                self.op(POP);
                                UNDEFINED_LITERAL
                            }
                            Delete => unreachable!(),
                        };
                        self.op(code);
                    }
                }
            }
            _ => return Err(unsupported(node, "expression")),
        }
        self.span = old;
        Ok(())
    }
}

fn binary(op: BinaryOperator) -> i32 {
    use BinaryOperator::*;
    match op {
        Addition => B_PLUS,
        Subtraction => B_MINUS,
        Multiplication => B_ASTERISK,
        Division => B_SLASH,
        Remainder => B_PERCENT,
        Exponential => B_ASTERISK_ASTERISK,
        ShiftLeft => B_LESS_THAN_LESS_THAN,
        ShiftRight => B_GREATER_THAN_GREATER_THAN,
        ShiftRightZeroFill => B_GREATER_THAN_GREATER_THAN_GREATER_THAN,
        BitwiseOR => B_BAR,
        BitwiseXOR => B_CARET,
        BitwiseAnd => B_AMPERSAND,
        Equality => B_EQUALS_EQUALS,
        StrictEquality => B_EQUALS_EQUALS_EQUALS,
        Inequality => B_EXCLAMATION_EQUALS,
        StrictInequality => B_EXCLAMATION_EQUALS_EQUALS,
        GreaterThan => B_GREATER_THAN,
        GreaterEqualThan => B_GREATER_THAN_EQUALS,
        LessThan => B_LESS_THAN,
        LessEqualThan => B_LESS_THAN_EQUALS,
        Instanceof => INSTANCE_OF,
        In => B_IN,
    }
}
