//! Statement completion, control flow and lexical scope lifetimes.
use super::*;

impl Generator<'_> {
    pub(super) fn statement(&mut self, node: &Statement) -> Result {
        use Statement::*;
        let old = self.span;
        self.span = node.span();
        match node {
            #[cfg(feature = "modules")]
            ImportDeclaration(_)
            | ExportAllDeclaration(_)
            | ExportNamedDeclaration(_)
            | ExportFromDeclaration(_) => (),
            #[cfg(feature = "modules")]
            ExportDeclaration(d) => match &d.declaration {
                Declaration::VariableDeclaration(v) => self.declaration(v)?,
                Declaration::ClassDeclaration(c) => self.class_declaration(c)?,
                Declaration::FunctionDeclaration(_) => (),
                _ => return Err(unsupported(node, "export declaration")),
            },
            #[cfg(feature = "modules")]
            ExportDefaultDeclaration(d) => match &d.declaration {
                ExportDefaultDeclarationKind::ClassDeclaration(c) => self.class_declaration(c)?,
                ExportDefaultDeclarationKind::FunctionDeclaration(_) => (),
                e if e.is_expression() => {
                    let slot = self.access("*default*");
                    if slot.is_none() {
                        self.reference("*default*", self.span);
                        self.op(RESOLVE_SCOPE);
                    }
                    self.named(e.to_expression(), "default")?;
                    if let Some(a) = slot {
                        self.slot(a);
                        self.op(SET_INITIALIZED_STATIC);
                        self.op(POP);
                        self.internal = true;
                        self.slot(a);
                        self.op(FREEZE_VARIABLE_STATIC);
                        self.internal = false;
                    } else {
                        self.op(SET_INITIALIZED);
                        self.op(POP);
                        self.internal = true;
                        self.reference("*default*", self.span);
                        self.op(FREEZE_VARIABLE);
                        self.op(POP);
                        self.op(POP);
                        self.internal = false;
                    }
                }
                _ => return Err(unsupported(node, "default declaration")),
            },
            ClassDeclaration(c) => self.class_declaration(c)?,
            FunctionDeclaration(f) => {
                let id = f.node_id.get();
                let old_scope = self.scope;
                if let Some(&scope) = self.analysis.if_blocks.get(&id) {
                    self.scope = scope;
                    self.open_scope();
                }
                if self.analysis.hoisted.contains(&id) {
                    let n = f.id.as_ref().unwrap().name.as_str();
                    let skip = self.out.label();
                    self.internal = true;
                    self.offset(skip);
                    self.lit(n);
                    self.op(RESOLVE_FUNCTION_VAR);
                    self.op(JUMP_IF_NOT);
                    self.lit(n);
                    self.op(RESOLVE_FUNCTION_VAR);
                    self.lit(n);
                    self.reference(n, self.span);
                    self.op(GET);
                    self.op(SET);
                    self.op(POP);
                    self.out.bind(skip);
                    self.internal = false;
                }
                if self.scope != old_scope {
                    self.close_scope();
                    self.scope = old_scope;
                }
            }
            EmptyStatement(_) => (),
            ReturnStatement(s) => {
                if let Some(arg) = &s.argument {
                    self.expr(arg)?;
                } else {
                    self.op(UNDEFINED_LITERAL);
                }
                if s.argument.is_some() && self.async_generator {
                    self.op(AWAIT);
                }
                self.op(if self.try_depth > 0 {
                    RETURN_IN_TRY_CATCH_FINALLY
                } else {
                    RETURN
                });
            }
            DebuggerStatement(_) => {
                self.op(DEBUGGER);
                self.op(AFTER_DEBUGGER);
            }
            ExpressionStatement(s) => {
                self.expr(&s.expression)?;
                self.complete();
            }
            ThrowStatement(s) => {
                self.expr(&s.argument)?;
                self.op(if self.try_depth > 0 {
                    THROW_IN_TRY_CATCH_FINALLY
                } else {
                    THROW
                });
            }
            WhileStatement(s) => self.loop_body(&s.test, &s.body, false)?,
            DoWhileStatement(s) => self.loop_body(&s.test, &s.body, true)?,
            LabeledStatement(l) => {
                let end = self.out.label();
                let label = l.label.name.to_string();
                self.targets.push(Target {
                    name: Some(label),
                    exit: end,
                    next: None,
                    outside: self.regions.len(),
                    inside: self.regions.len(),
                });

                self.statement(&l.body)?;

                self.targets.pop();
                self.out.bind(end);
            }
            BreakStatement(s) => self.jump(s.label.as_ref().map(|l| l.name.as_str()), false)?,
            ContinueStatement(s) => self.jump(s.label.as_ref().map(|l| l.name.as_str()), true)?,
            SwitchStatement(s) => {
                let outside = self.regions.len();
                let end = self.out.label();
                let exit = self.out.label();
                let outer = self.scope;
                self.scope = self.analysis.scope_at[&s.node_id.get()];
                self.lit("[switch]");
                self.int(var_type::VAR);
                self.int(1);
                self.op(ENTER_SCOPE);
                self.regions.push(Region::Scope);
                self.reference("[switch]", self.span);
                let inner = self.scope;
                self.scope =
                    self.analysis.scope_at[&oxc_syntax::node::GetNodeId::node_id(&s.discriminant)];
                self.expr(&s.discriminant)?;
                self.scope = inner;
                self.op(SET);
                self.op(POP);
                self.reset();
                let scoped = self.open_scope();
                self.targets.push(Target {
                    name: None,
                    exit: end,
                    next: None,
                    outside,
                    inside: self.regions.len(),
                });
                let entries: Vec<_> = s.cases.iter().map(|_| self.out.label()).collect();
                let mut default = exit;
                for (case, &label) in s.cases.iter().zip(&entries) {
                    if let Some(test) = &case.test {
                        self.offset(label);
                        self.reference("[switch]", self.span);
                        self.op(GET);
                        self.expr(test)?;
                        self.op(B_EQUALS_EQUALS_EQUALS);
                        self.op(JUMP_IF);
                    } else {
                        default = label;
                    }
                }
                self.offset(default);
                self.op(JUMP);
                for (case, &label) in s.cases.iter().zip(&entries) {
                    self.out.bind(label);
                    for child in &case.consequent {
                        self.statement(child)?;
                    }
                }
                self.out.bind(exit);
                if scoped {
                    self.close_scope();
                }
                self.op(LEAVE_SCOPE);
                self.regions.pop();
                self.out.bind(end);
                self.targets.pop();
                self.scope = outer;
            }
            IfStatement(s) => {
                if self.options.eval_mode {
                    self.op(UNDEFINED_LITERAL);
                    self.complete();
                }
                let no = self.out.label();
                let end = self.out.label();
                self.offset(no);
                self.expr(&s.test)?;
                self.op(JUMP_IF_NOT);
                self.statement(&s.consequent)?;
                self.offset(end);
                self.op(JUMP);
                self.out.bind(no);
                if let Some(other) = &s.alternate {
                    self.statement(other)?;
                }
                self.out.bind(end);
            }
            BlockStatement(s) => self.block(s)?,
            VariableDeclaration(v) => self.declaration(v)?,
            WithStatement(s) => {
                self.reset();
                self.expr(&s.object)?;
                self.op(ENTER_WITH);
                self.regions.push(Region::Scope);
                self.with_depth += 1;
                let parent = self.scope;
                self.scope = self.analysis.scope_at[&oxc_syntax::node::GetNodeId::node_id(&s.body)];
                self.statement(&s.body)?;
                self.scope = parent;
                self.regions.pop();
                self.with_depth -= 1;
                self.internal = true;
                self.op(LEAVE_SCOPE);
                self.internal = false;
            }
            TryStatement(t) => {
                let end = self.out.label();
                let catch = self.out.label();
                let finally = self.out.label();
                self.reset();
                self.offset(end);
                if t.handler.is_some() {
                    self.offset(catch);
                } else {
                    self.lit(-1.);
                }
                if t.finalizer.is_some() {
                    self.offset(finally);
                } else {
                    self.lit(-1.);
                }
                let mut catch_name = None;
                if let Some(param) = t.handler.as_ref().and_then(|h| h.param.as_ref()) {
                    if let Ok(n) = binding_id(&param.pattern) {
                        self.lit(n);
                    } else {
                        let n = format!("[catch:{}]", self.name_counter);
                        self.name_counter += 1;
                        self.lit(n.as_str());
                        catch_name = Some(n);
                    }
                } else {
                    self.op(UNDEFINED_LITERAL);
                }
                self.op(INIT_TRY_CATCH);
                self.regions.push(Region::Try);
                self.try_depth += 1;
                let changes = self.strict_changes;
                self.block(&t.block)?;
                self.op(EXIT_TRY_CATCH_FINALLY);
                if let Some(h) = &t.handler {
                    self.out.bind(catch);
                    if self.strict_changes != changes {
                        self.int(0);
                        self.op(SET_STRICT);
                    }
                    let outer = self.scope;
                    self.scope = self.analysis.scope_at[&h.node_id.get()];
                    if let Some(n) = &catch_name {
                        let p = &h.param.as_ref().unwrap().pattern;
                        let names = p.get_binding_identifiers();
                        if !names.is_empty() {
                            for id in &names {
                                self.lit(id.name.as_str());
                                self.int(var_type::LET);
                            }
                            self.int(names.len() as i32);
                            self.op(ENTER_SCOPE);
                        }
                        self.initialize(p, var_type::LET, None, |g| {
                            g.reference(n, g.span);
                            g.op(GET);
                            Ok(())
                        })?;
                    }
                    self.reset();
                    self.block(&h.body)?;
                    if catch_name.is_some() {
                        self.internal = true;
                        self.op(LEAVE_SCOPE);
                        self.internal = false;
                    }
                    self.scope = outer;
                    self.op(EXIT_TRY_CATCH_FINALLY);
                }
                if let Some(b) = &t.finalizer {
                    self.out.bind(finally);
                    if self.strict_changes != changes {
                        self.int(0);
                        self.op(SET_STRICT);
                    }
                    self.reset();
                    self.block(b)?;
                    self.op(EXIT_TRY_CATCH_FINALLY);
                }
                self.regions.pop();
                self.try_depth -= 1;
                self.out.bind(end);
            }
            ForOfStatement(f) => {
                self.iteration(f.node_id.get(), &f.left, &f.right, &f.body, true, f.r#await)?
            }
            ForInStatement(f) => {
                self.iteration(f.node_id.get(), &f.left, &f.right, &f.body, false, false)?
            }
            ForStatement(f) => {
                let region = self.resource_for(f);
                self.reset();
                let outer = self.scope;
                self.scope = self.analysis.scope_at[&f.node_id.get()];
                let scoped = self.open_scope();
                if let Some(init) = &f.init {
                    if let ForStatementInit::VariableDeclaration(v) = init {
                        self.declaration(v)?;
                    } else {
                        self.expr(init.to_expression())?;
                        self.op(POP);
                    }
                }
                let head = self.out.label();
                let next = self.out.label();
                let exit = self.out.label();
                let end = self.out.label();
                self.loop_target(end, next, usize::from(scoped));
                if scoped {
                    self.copy_iteration(false);
                }
                self.out.bind(head);
                if let Some(test) = &f.test {
                    self.offset(exit);
                    self.expr(test)?;
                    self.op(JUMP_IF_NOT);
                }
                self.reset();
                self.statement(&f.body)?;
                self.out.bind(next);
                if scoped {
                    self.copy_iteration(false);
                }
                if let Some(update) = &f.update {
                    self.expr(update)?;
                    self.op(POP);
                }
                self.offset(head);
                self.op(JUMP);
                self.out.bind(exit);
                if scoped {
                    self.close_scope();
                }
                self.out.bind(end);
                self.scope = outer;
                self.targets.pop();
                if let Some(region) = region {
                    self.end_finally(region, true, None);
                }
            }
            _ => return Err(unsupported(node, "statement")),
        }
        self.span = old;
        Ok(())
    }
    pub(super) fn loop_target(&mut self, exit: Label, next: Label, scopes: usize) {
        let inside = self.regions.len();
        for t in self
            .targets
            .iter_mut()
            .rev()
            .take_while(|t| t.name.is_some())
        {
            if t.next.is_none() {
                t.next = Some(next);
                t.inside = inside;
            }
        }
        self.targets.push(Target {
            name: None,
            exit,
            next: Some(next),
            outside: inside - scopes,
            inside,
        });
    }
    fn jump(&mut self, name: Option<&str>, continues: bool) -> Result {
        let target = self
            .targets
            .iter()
            .rev()
            .find(|t| t.name.as_deref() == name && (!continues || t.next.is_some()))
            .ok_or(CompileError::Unsupported {
                offset: self.span.start,
                construct: "jump destination",
            })?;
        let (dest, depth) = if continues {
            (target.next.unwrap(), target.inside)
        } else {
            (target.exit, target.outside)
        };
        let mut crossed = 0;
        let mut scopes = 0;
        for i in (depth..self.regions.len()).rev() {
            match self.regions[i] {
                Region::Scope => scopes += 1,
                Region::Try => {
                    crossed += 1;
                    scopes = 0;
                }
                Region::Iterator(asynchronous) => {
                    crossed += 1;
                    scopes = 0;
                    if i != depth || !continues {
                        let after = self.out.label();
                        self.int(crossed);
                        self.offset(after);
                        self.op(BREAK_IN_TRY_CATCH_FINALLY);
                        self.out.bind(after);
                        crossed = 0;
                        self.close_iterator(asynchronous, false);
                    }
                }
            }
        }
        if crossed > 0 {
            let after = self.out.label();
            self.int(crossed);
            self.offset(after);
            self.op(BREAK_IN_TRY_CATCH_FINALLY);
            self.out.bind(after);
        }
        for _ in 0..scopes {
            self.op(LEAVE_SCOPE);
        }
        self.offset(dest);
        self.op(JUMP);
        Ok(())
    }
    pub(super) fn reset(&mut self) {
        if self.options.eval_mode {
            self.op(UNDEFINED_LITERAL);
            self.complete();
        }
    }
    pub(super) fn open_scope(&mut self) -> bool {
        if self.analysis.scopes[self.scope].bindings.is_empty() {
            return false;
        }
        self.regions.push(Region::Scope);
        self.internal = true;
        self.variables();
        self.enter(ENTER_SCOPE);
        self.internal = false;
        if let Some(list) = self.analysis.block_functions.get(&self.scope).cloned() {
            for (name, id) in list {
                self.reference(&name, self.span);
                self.define(id, Some(&name));
                self.op(SET_INITIALIZED);
                self.op(POP);
            }
        }
        true
    }
    pub(super) fn close_scope(&mut self) {
        self.regions.pop();
        self.internal = true;
        self.op(LEAVE_SCOPE);
        self.internal = false;
    }
    fn block(&mut self, b: &BlockStatement) -> Result {
        let outer = self.scope;
        let old = self.span;
        self.span = b.span;
        self.scope = self.analysis.scope_at[&b.node_id.get()];
        let region = self.resource_block(&b.body);
        let scoped = self.open_scope();
        for child in &b.body {
            self.statement(child)?;
        }
        if scoped {
            self.close_scope();
        }
        if let Some(region) = region {
            self.end_finally(region, true, None);
        }
        self.scope = outer;
        self.span = old;
        Ok(())
    }
    pub(super) fn copy_iteration(&mut self, iterator: bool) {
        self.internal = !iterator;
        let mut vars = self.analysis.scopes[self.scope].bindings.clone();
        if iterator {
            vars.truncate(1);
        }
        let slots: Option<Vec<_>> = vars.iter().map(|(name, _)| self.access(name)).collect();
        if let Some(slots) = slots {
            for &a in &slots {
                self.slot(a);
                self.op(if a.2 {
                    GET_STATIC_UNCHECKED
                } else {
                    GET_STATIC
                });
            }
            self.internal = true;
            self.op(LEAVE_SCOPE);
            self.variables();
            self.enter(ENTER_SCOPE);
            self.internal = !iterator;
            for (&a, (_, kind)) in slots.iter().zip(&vars).rev() {
                self.slot(a);
                self.op(SET_INITIALIZED_STATIC);
                self.op(POP);
                if *kind == var_type::CONST {
                    self.slot(a);
                    self.op(FREEZE_VARIABLE_STATIC);
                }
            }
        } else {
            for (name, kind) in &vars {
                self.lit(name.as_str());
                self.reference(name, self.span);
                self.op(GET);
                self.int(if *kind == var_type::CONST { 3 } else { 1 });
            }
            self.int(vars.len() as i32);
            self.internal = true;
            self.op(LEAVE_SCOPE);
            self.variables();
            self.enter(ENTER_SCOPE);
            self.internal = !iterator;
            self.op(GET_RECORD);
            self.op(SET_MULTIPLE);
        }
        self.internal = false;
    }
    pub(super) fn declaration(&mut self, v: &VariableDeclaration) -> Result {
        let old = self.span;
        self.span = v.span;

        self.span.end = v.declarations.last().unwrap().span.end;
        for d in &v.declarations {
            let BindingPattern::BindingIdentifier(id) = &d.id else {
                let init = d
                    .init
                    .as_ref()
                    .ok_or_else(|| unsupported(d, "uninitialized binding pattern"))?;
                let kind = match v.kind {
                    VariableDeclarationKind::Var => var_type::VAR,
                    VariableDeclarationKind::Let => var_type::LET,
                    _ => var_type::CONST,
                };
                self.initialize(&d.id, kind, None, |g| g.expr(init))?;
                continue;
            };
            if let Some(a) = self.access(id.name.as_str()) {
                if let Some(init) = &d.init {
                    self.named(init, id.name.as_str())?;
                    self.register(v.kind)?;
                    self.slot(a);
                    self.op(SET_INITIALIZED_STATIC);
                    self.op(POP);
                }
                if matches!(
                    v.kind,
                    VariableDeclarationKind::Const
                        | VariableDeclarationKind::Using
                        | VariableDeclarationKind::AwaitUsing
                ) || (v.kind == VariableDeclarationKind::Let && d.init.is_none())
                {
                    self.internal = true;
                    self.slot(a);
                    self.op(if d.init.is_some() {
                        FREEZE_VARIABLE_STATIC
                    } else {
                        DE_TDZ_STATIC
                    });
                    self.internal = false;
                }
                continue;
            }
            if let Some(init) = &d.init {
                self.reference(id.name.as_str(), id.span);
                self.op(RESOLVE_SCOPE);
                self.named(init, id.name.as_str())?;
                self.register(v.kind)?;
                self.op(if v.kind == VariableDeclarationKind::Var {
                    SET
                } else {
                    SET_INITIALIZED
                });
                self.op(POP);
            }
            if matches!(
                v.kind,
                VariableDeclarationKind::Const
                    | VariableDeclarationKind::Using
                    | VariableDeclarationKind::AwaitUsing
            ) || (v.kind == VariableDeclarationKind::Let && d.init.is_none())
            {
                self.internal = matches!(
                    v.kind,
                    VariableDeclarationKind::Const
                        | VariableDeclarationKind::Using
                        | VariableDeclarationKind::AwaitUsing
                );
                self.reference(id.name.as_str(), id.span);
                self.op(if self.internal {
                    FREEZE_VARIABLE
                } else {
                    DE_TDZ
                });
                self.op(POP);
                self.op(POP);
                self.internal = false;
            }
        }

        self.span = old;
        Ok(())
    }
    fn loop_body(&mut self, test: &Expression, body: &Statement, post: bool) -> Result {
        let head = self.out.label();
        let exit = self.out.label();
        let next = if post { self.out.label() } else { head };
        self.loop_target(exit, next, 0);
        if self.options.eval_mode {
            self.op(UNDEFINED_LITERAL);
            self.complete();
        }
        self.out.bind(head);
        if post {
            self.statement(body)?;
            self.out.bind(next);
            self.offset(head);
            self.expr(test)?;
            self.op(JUMP_IF);
        } else {
            self.offset(exit);
            self.expr(test)?;
            self.op(JUMP_IF_NOT);
            self.statement(body)?;
            self.offset(head);
            self.op(JUMP);
        }
        self.targets.pop();
        self.out.bind(exit);
        Ok(())
    }
}
