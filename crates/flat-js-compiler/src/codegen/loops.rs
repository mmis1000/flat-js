use super::*;

#[derive(Copy, Clone)]
pub(super) enum Region {
    Scope,
    Try,
    Iterator(bool),
}

fn resource(kind: VariableDeclarationKind) -> bool {
    matches!(
        kind,
        VariableDeclarationKind::Using | VariableDeclarationKind::AwaitUsing
    )
}

impl Generator<'_> {
    pub(super) fn register(&mut self, kind: VariableDeclarationKind) -> Result {
        if resource(kind) {
            #[cfg(feature = "resources")]
            {
                self.int(i32::from(kind == VariableDeclarationKind::AwaitUsing));
                self.op(ADD_DISPOSABLE_RESOURCE);
            }
            #[cfg(not(feature = "resources"))]
            return Err(CompileError::Unsupported {
                offset: self.span.start,
                construct: "resources disabled",
            });
        }
        Ok(())
    }
    pub(super) fn resource_block(&mut self, body: &[Statement]) -> Option<(Label, Label)> {
        body.iter()
            .any(|s| matches!(s,Statement::VariableDeclaration(v) if resource(v.kind)))
            .then(|| self.begin_finally(Region::Try))
    }
    pub(super) fn resource_for(&mut self, f: &ForStatement) -> Option<(Label, Label)> {
        matches!(&f.init,Some(ForStatementInit::VariableDeclaration(v)) if resource(v.kind))
            .then(|| self.begin_finally(Region::Try))
    }
    fn begin_finally(&mut self, region: Region) -> (Label, Label) {
        let exit = self.out.label();
        let cleanup = self.out.label();
        self.offset(exit);
        self.lit(-1.);
        self.offset(cleanup);
        self.op(UNDEFINED_LITERAL);
        self.op(INIT_TRY_CATCH);
        self.try_depth += 1;
        self.regions.push(region);
        (cleanup, exit)
    }
    pub(super) fn end_finally(
        &mut self,
        (cleanup, exit): (Label, Label),
        dispose: bool,
        iter: Option<bool>,
    ) {
        self.regions.pop();
        self.try_depth -= 1;
        self.op(EXIT_TRY_CATCH_FINALLY);
        self.out.bind(cleanup);
        #[cfg(feature = "resources")]
        if dispose {
            self.op(DISPOSE_RESOURCES);
        }
        #[cfg(not(feature = "resources"))]
        let _ = dispose;
        if let Some(asynchronous) = iter {
            let skip = self.out.label();
            let ret = self.out.label();
            self.offset(skip);
            self.op(PENDING_COMPLETION);
            self.op(JUMP_IF_NOT);
            self.offset(ret);
            self.op(PENDING_COMPLETION);
            self.int(flat_js_bytecode::resolve_type::RETURN);
            self.op(B_EQUALS_EQUALS_EQUALS);
            self.op(JUMP_IF);
            self.close_iterator(asynchronous, true);
            self.offset(skip);
            self.op(JUMP);
            self.out.bind(ret);
            self.close_iterator(asynchronous, false);
            self.out.bind(skip);
        }
        self.op(EXIT_TRY_CATCH_FINALLY);
        self.out.bind(exit);
    }
    pub(super) fn close_iterator(&mut self, asynchronous: bool, throwing: bool) {
        if !asynchronous {
            self.reference("[iter]", self.span);
            self.op(GET);
            self.lit(Literal::Boolean(throwing));
            self.op(ITERATOR_CLOSE);
            return;
        }
        let exit = self.out.label();
        let hidden = self.out.label();
        let done = self.out.label();
        if throwing {
            self.offset(exit);
            self.offset(hidden);
            self.lit(-1.);
            self.op(UNDEFINED_LITERAL);
            self.op(INIT_TRY_CATCH);
        }
        self.reference("[iter]", self.span);
        self.op(GET);
        self.op(ASYNC_ITERATOR_RETURN);
        self.offset(done);
        self.op(DUPLICATE_SECOND);
        self.op(JUMP_IF_NOT);
        self.lit("value");
        self.op(GET);
        self.op(AWAIT);
        if !throwing {
            self.op(REQUIRE_ITERATOR_RESULT);
        }
        self.out.bind(done);
        self.op(POP);
        if throwing {
            self.op(EXIT_TRY_CATCH_FINALLY);
            self.out.bind(hidden);
            self.op(EXIT_TRY_CATCH_FINALLY);
            self.out.bind(exit);
        }
    }
    pub(super) fn iteration(
        &mut self,
        id: NodeId,
        left: &ForStatementLeft,
        right: &Expression,
        body: &Statement,
        of: bool,
        asynchronous: bool,
    ) -> Result {
        self.reset();
        let outer = self.scope;
        self.scope = self.analysis.scope_at[&id];
        let decl = if let ForStatementLeft::VariableDeclaration(d) = left {
            Some(d.as_ref())
        } else {
            None
        };
        let lexical = decl.is_some_and(|d| d.kind != VariableDeclarationKind::Var);
        let constant = decl.is_some_and(|d| {
            d.kind != VariableDeclarationKind::Var && d.kind != VariableDeclarationKind::Let
        });
        let dispose = decl.is_some_and(|d| resource(d.kind));
        let iterator = if asynchronous {
            GET_ASYNC_ITERATOR
        } else if of {
            GET_ITERATOR
        } else {
            GET_PROPERTY_ITERATOR
        };
        self.open_scope();
        if lexical {
            self.expr(right)?;
            self.close_scope();
            self.op(iterator);
            self.open_scope();
            self.int(0);
            self.int(self.analysis.scopes[self.scope].bindings.len() as i32 - 1);
            self.op(SET_INITIALIZED_STATIC);
        } else {
            if let Some(d) = decl.filter(|d| d.declarations[0].init.is_some()) {
                self.declaration(d)?;
            }
            self.reference("[iter]", self.span);
            self.expr(right)?;
            self.op(iterator);
            self.op(SET);
        }
        self.op(POP);
        let head = self.out.label();
        let leave = self.out.label();
        let end = self.out.label();
        let next = self.out.label();
        self.loop_target(end, next, 1);
        self.out.bind(head);
        self.offset(leave);
        self.reference("[entry]", self.span);
        self.reference("[iter]", self.span);
        self.op(GET);
        self.op(if asynchronous {
            ASYNC_ITERATOR_NEXT
        } else if of {
            ITERATOR_NEXT
        } else {
            NEXT_ENTRY
        });
        if asynchronous {
            self.op(AWAIT);
        }
        self.op(SET);
        self.op(ENTRY_IS_DONE);
        self.op(JUMP_IF);
        let region = if of {
            self.reference("[entry]", self.span);
            self.reference("[entry]", self.span);
            self.op(GET);
            self.lit("value");
            self.op(GET);
            self.op(SET);
            self.op(POP);
            Some(self.begin_finally(Region::Iterator(asynchronous)))
        } else {
            None
        };
        let value = |g: &mut Self| -> Result {
            g.reference("[entry]", g.span);
            g.op(GET);
            if !of {
                g.op(ENTRY_GET_VALUE);
            }
            if let Some(d) = decl {
                g.register(d.kind)?;
            }
            Ok(())
        };
        let identifier = match left {
            ForStatementLeft::VariableDeclaration(d) => {
                let p = &d.declarations[0].id;
                if let BindingPattern::BindingIdentifier(n) = p {
                    Some((n.name.as_str(), n.span))
                } else {
                    self.initialize(
                        p,
                        if constant {
                            var_type::CONST
                        } else if lexical {
                            var_type::LET
                        } else {
                            var_type::VAR
                        },
                        None,
                        value,
                    )?;
                    None
                }
            }
            ForStatementLeft::AssignmentTargetIdentifier(n) => Some((n.name.as_str(), n.span)),
            other => {
                let target = other.to_assignment_target();
                if let Some(t) = target.as_simple_assignment_target() {
                    self.left(t)?;
                    value(self)?;
                    self.op(SET);
                    self.op(POP);
                } else {
                    self.assign_pattern(target, false, value)?;
                }
                None
            }
        };
        if let Some((name, span)) = identifier {
            if let Some(a) = self.access(name) {
                value(self)?;
                self.slot(a);
                self.op(if lexical {
                    SET_INITIALIZED_STATIC
                } else if a.2 {
                    SET_STATIC_UNCHECKED
                } else {
                    SET_STATIC
                });
                self.op(POP);
                if constant {
                    self.internal = true;
                    self.slot(a);
                    self.op(FREEZE_VARIABLE_STATIC);
                    self.internal = false;
                }
            } else {
                self.reference(name, span);
                if !lexical {
                    self.op(RESOLVE_SCOPE);
                }
                value(self)?;
                self.op(if lexical { SET_INITIALIZED } else { SET });
                self.op(POP);
                if constant {
                    self.internal = true;
                    self.reference(name, span);
                    self.op(FREEZE_VARIABLE);
                    self.op(POP);
                    self.op(POP);
                    self.internal = false;
                }
            }
        }
        self.statement(body)?;
        if let Some(r) = region {
            self.end_finally(r, dispose, Some(asynchronous));
        }
        self.out.bind(next);
        self.copy_iteration(true);
        self.offset(head);
        self.op(JUMP);
        self.out.bind(leave);
        self.close_scope();
        self.out.bind(end);
        self.targets.pop();
        self.scope = outer;
        Ok(())
    }
}
