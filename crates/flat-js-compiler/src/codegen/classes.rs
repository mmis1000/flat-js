use super::*;

fn simple(expr: &Expression) -> bool {
    use Expression::*;
    match expr {
        StaticMemberExpression(m) => simple(&m.object),
        Identifier(_) | StringLiteral(_) | NumericLiteral(_) | NullLiteral(_)
        | ThisExpression(_) => true,
        _ => false,
    }
}

fn decorators<'a>(m: &'a ClassElement<'a>) -> &'a [Decorator<'a>] {
    match m {
        ClassElement::PropertyDefinition(p) => &p.decorators,
        ClassElement::MethodDefinition(p) => &p.decorators,
        ClassElement::AccessorProperty(p) => &p.decorators,
        _ => &[],
    }
}

impl Generator<'_> {
    #[cfg(feature = "decorators")]
    fn decorate(&mut self, list: &[Decorator], class: bool) -> Result {
        for d in list {
            let expr = d.expression.without_parentheses();
            if let Some(m) = expr.as_member_expression() {
                self.member(m)?;
                self.op(GET_KEEP_CTX);
                self.op(SWAP);
                self.op(POP);
            } else {
                self.op(UNDEFINED_LITERAL);
                self.expr(expr)?;
            }
        }
        self.int(list.len() as i32);
        self.int(i32::from(class));
        self.op(COLLECT_DECORATORS);
        Ok(())
    }
    pub(super) fn class_declaration(&mut self, c: &Class) -> Result {
        let id = c.id.as_ref();
        let name = id.map_or("*default*", |id| id.name.as_str());
        let slot = if id.is_none() {
            self.access(name)
        } else {
            None
        };
        if slot.is_none() {
            self.reference(name, id.map_or(self.span, |id| id.span));
        }
        self.class_value(c, if id.is_none() { Some("default") } else { None }, false)?;
        if let Some(a) = slot {
            self.slot(a);
            self.op(SET_INITIALIZED_STATIC);
        } else {
            self.op(SET_INITIALIZED);
        }
        self.op(POP);
        Ok(())
    }
    pub(super) fn class_value(&mut self, c: &Class, inferred: Option<&str>, stack: bool) -> Result {
        let name = c.id.as_ref().map(|id| id.name.as_str());
        let runtime = inferred.or(name).unwrap_or("");
        let members = &c.body.body;
        let decorated =
            !c.decorators.is_empty() || members.iter().any(|m| !decorators(m).is_empty());
        #[cfg(not(feature = "decorators"))]
        if decorated
            || members
                .iter()
                .any(|m| matches!(m, ClassElement::AccessorProperty(_)))
        {
            return Err(unsupported(c, "decorators disabled"));
        }
        let outer = self.scope;
        let strict = !self.analysis.scopes[outer].strict
            && (decorated
                || c.heritage.as_ref().is_some_and(|h| !simple(&h.expression))
                || members.iter().any(|m| {
                    m.property_key()
                        .and_then(|k| k.as_expression())
                        .is_some_and(|e| !simple(e))
                }));
        if strict {
            self.strict_changes += 1;
            self.int(1);
            self.op(SET_STRICT);
        }
        self.scope = self.analysis.scope_at[&c.node_id.get()];
        let slot = name.and_then(|n| self.access(n));
        let scoped = self.open_scope();
        if let Some(n) = name {
            if let Some(a) = slot {
                self.internal = true;
                self.slot(a);
                self.op(FREEZE_VARIABLE_STATIC);
                self.internal = false;
            } else {
                self.reference(n, self.span);
                self.op(FREEZE_VARIABLE);
                if decorated {
                    self.op(POP);
                    self.op(POP);
                }
            }
        }
        #[cfg(feature = "decorators")]
        if decorated {
            self.decorate(&c.decorators, true)?;
            if stack {
                self.op(SWAP);
            }
        }
        if let Some(h) = &c.heritage {
            self.reference("[super]", self.span);
            self.expr(&h.expression)?;
            self.op(SET_INITIALIZED);
            self.op(POP);
        }
        let ctor = members.iter().find_map(|m| match m {
            ClassElement::MethodDefinition(m) if m.kind == MethodDefinitionKind::Constructor => {
                Some(m)
            }
            _ => None,
        });
        if let Some(method) = ctor {
            if stack {
                self.op(DUPLICATE);
            } else {
                self.lit(runtime);
            }
            let p = self.analysis.places[&method.value.node_id.get()];
            self.int(p.length);
            self.offset(p.entry);
            self.offset(p.body);
            self.int(p.kind as i32);
            self.op(DEFINE_FUNCTION);
        } else {
            self.op(if c.heritage.is_some() {
                NULL_LITERAL
            } else {
                UNDEFINED_LITERAL
            });
        }
        if c.heritage.is_some() {
            self.reference("[super]", self.span);
            self.op(GET);
        } else {
            self.op(UNDEFINED_LITERAL);
        }
        if stack {
            self.op(UNDEFINED_LITERAL);
        } else {
            self.lit(runtime);
        }
        self.class_spans.extend([
            self.out.pc() as u32,
            self.utf16(c.span.start),
            self.utf16(c.span.end),
        ]);
        self.op(CREATE_CLASS);
        if decorated {
            self.int(i32::from(stack));
            self.op(BEGIN_DECORATORS);
        }
        for (n, _) in self.analysis.scopes[self.scope].bindings.clone() {
            if n.starts_with("[#") {
                self.lit(n.as_str());
                self.op(CREATE_PRIVATE_NAME);
            }
        }
        let mut has_static = false;
        for member in members {
            let is_static = member.r#static();
            let private = member
                .property_key()
                .is_some_and(|k| k.is_private_identifier());
            let dec = decorators(member);
            #[cfg(feature = "decorators")]
            if !dec.is_empty() {
                self.decorate(dec, false)?;
            }
            match member {
                ClassElement::StaticBlock(b) => {
                    has_static = true;
                    self.define(b.node_id.get(), Some(""));
                    self.op(DEFINE_STATIC_BLOCK);
                }
                ClassElement::AccessorProperty(_) | ClassElement::PropertyDefinition(_) => {
                    has_static |= is_static;
                    let (id, code) = match member {
                        ClassElement::PropertyDefinition(p) => {
                            (p.node_id.get(), DEFINE_CLASS_FIELD)
                        }
                        ClassElement::AccessorProperty(p) => {
                            (p.node_id.get(), DEFINE_AUTO_ACCESSOR)
                        }
                        _ => unreachable!(),
                    };
                    let key = member.property_key().unwrap();
                    if let PropertyKey::PrivateIdentifier(id) = key {
                        self.lit(format!("[#{}]", id.name).as_str());
                    } else {
                        self.key(key)?;
                    }
                    self.int(i32::from(private));
                    self.define(id, Some(""));
                    self.int(i32::from(is_static));
                    self.op(code);
                }
                ClassElement::MethodDefinition(m) => {
                    if m.kind == MethodDefinitionKind::Constructor {
                        continue;
                    }
                    let special = private || !dec.is_empty();
                    if !special {
                        self.op(DUPLICATE);
                        if !is_static {
                            self.lit("prototype");
                            self.op(GET);
                        }
                    }
                    if let PropertyKey::PrivateIdentifier(id) = &m.key {
                        self.lit(format!("#{}", id.name).as_str());
                    } else {
                        self.key(&m.key)?;
                    }
                    self.op(DUPLICATE);
                    self.define(m.value.node_id.get(), None);
                    if special {
                        self.int(i32::from(is_static));
                        self.op(if private {
                            DEFINE_PRIVATE_METHOD
                        } else {
                            DEFINE_DECORATED_METHOD
                        });
                    } else {
                        self.int(0);
                        self.op(match m.kind {
                            MethodDefinitionKind::Get => DEFINE_GETTER,
                            MethodDefinitionKind::Set => DEFINE_SETTER,
                            _ => DEFINE_METHOD,
                        });
                        self.op(POP);
                    }
                }
                _ => return Err(unsupported(member, "class element")),
            }
        }
        if decorated {
            self.op(APPLY_DECORATORS);
        }
        if let Some(n) = name {
            if let Some(a) = slot {
                self.op(DUPLICATE);
                self.slot(a);
                self.op(SET_INITIALIZED_STATIC);
                self.op(POP);
            } else {
                if decorated {
                    self.op(GET_RECORD);
                    self.op(SWAP);
                    self.lit(n);
                    self.op(SWAP);
                }
                self.op(SET_INITIALIZED);
            }
        }
        if decorated {
            self.op(FINISH_DECORATORS);
        } else if has_static {
            self.op(INITIALIZE_STATIC_ELEMENTS);
        }
        if scoped {
            self.op(LEAVE_SCOPE);
            self.regions.pop();
        }
        self.scope = outer;
        if strict {
            self.int(0);
            self.op(SET_STRICT);
        }
        Ok(())
    }
}
