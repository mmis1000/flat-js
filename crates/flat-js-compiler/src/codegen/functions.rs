//! Function prologues, hoisting, body entry and completion.
use super::*;

impl Generator<'_> {
    pub(super) fn segment(&mut self, nodes: &AstNodes, id: NodeId) -> Result {
        let place = self.analysis.places[&id];
        self.scope = self.analysis.scope_at[&id];
        self.async_generator = matches!(
            place.kind,
            fn_type::ASYNC_GENERATOR_DECLARATION
                | fn_type::ASYNC_GENERATOR_EXPRESSION
                | fn_type::ASYNC_GENERATOR_METHOD
        );
        self.outer_with =
            std::iter::successors(Some(self.scope), |&i| self.analysis.scopes[i].parent)
                .any(|i| self.analysis.scopes[i].boundary);
        self.root = self.scope;
        self.name_counter = 0;
        if self.root != 0 {
            self.options.eval_mode = false;
        }
        self.internal = true;
        #[cfg(feature = "function-table")]
        let entry = self.out.pc();
        self.out.bind(place.entry);
        if self.root != 0 {
            let span = function_span(nodes, id);
            let mut printed = span;
            if matches!(
                place.kind,
                fn_type::CONSTRUCTOR | fn_type::DERIVED_CONSTRUCTOR
            ) {
                let mut parent = nodes.parent_id(id);
                while !matches!(nodes.kind(parent), AstKind::Class(_)) {
                    parent = nodes.parent_id(parent);
                }
                printed = nodes.kind(parent).span();
            } else if matches!(nodes.parent_kind(id),AstKind::MethodDefinition(m) if m.r#static)
                || matches!(nodes.kind(id),AstKind::PropertyDefinition(p) if p.r#static)
                || matches!(nodes.kind(id),AstKind::AccessorProperty(p) if p.r#static)
            {
                let decorators = match nodes.kind(id) {
                    AstKind::PropertyDefinition(p) => p.decorators.as_slice(),
                    AstKind::AccessorProperty(p) => p.decorators.as_slice(),
                    _ => match nodes.parent_kind(id) {
                        AstKind::MethodDefinition(m) if m.value.node_id.get() == id => {
                            m.decorators.as_slice()
                        }
                        _ => &[],
                    },
                };
                let after = decorators.last().map_or(span.start, |d| d.span.end);
                let modifier = self.source.after(after);
                if self.source.text[modifier as usize..].starts_with("static") {
                    printed.start = self.source.after(modifier + 6);
                }
            }
            self.out.program.spans.extend([
                self.out.pc() as u32,
                self.utf16(printed.start),
                self.utf16(printed.end),
            ]);
            let original = match nodes.parent_kind(id) {
                AstKind::ExportDeclaration(d) => d.span.start,
                AstKind::ExportDefaultDeclaration(d) => d.span.start,
                _ => span.start,
            };
            self.span = Span::new(self.source.before(original), span.end);
        }
        let mut kind = place.kind;
        let mut concise = None;
        let (params, dirs, body) = match nodes.kind(id) {
            AstKind::Program(p) => (None, p.directives.as_slice(), p.body.as_slice()),
            AstKind::StaticBlock(b) => (None, &[][..], b.body.as_slice()),
            AstKind::PropertyDefinition(p) => {
                concise = p.value.as_ref();
                (None, &[][..], &[][..])
            }
            AstKind::AccessorProperty(p) => {
                concise = p.value.as_ref();
                (None, &[][..], &[][..])
            }
            AstKind::ArrowFunctionExpression(n) => match &n.body {
                ArrowFunctionBody::FunctionBody(b) => (
                    Some(n.params.as_ref()),
                    b.directives.as_slice(),
                    b.statements.as_slice(),
                ),
                expr => {
                    concise = Some(expr.to_expression());
                    (Some(n.params.as_ref()), &[][..], &[][..])
                }
            },
            AstKind::Function(n) => {
                if n.is_expression() && self.analysis.scopes[self.scope].self_name.is_none() {
                    use fn_type::*;
                    kind = match kind {
                        FUNCTION_EXPRESSION => FUNCTION_DECLARATION,
                        GENERATOR_EXPRESSION => GENERATOR_DECLARATION,
                        ASYNC_FUNCTION_EXPRESSION => ASYNC_FUNCTION_DECLARATION,
                        ASYNC_GENERATOR_EXPRESSION => ASYNC_GENERATOR_DECLARATION,
                        k => k,
                    };
                }
                let b = n.body.as_ref().unwrap();
                (
                    Some(n.params.as_ref()),
                    b.directives.as_slice(),
                    b.statements.as_slice(),
                )
            }
            _ => unreachable!(),
        };
        let mut param_names = vec![];
        let mut patterns = vec![];
        let mut simple = true;
        let mut rest = -1.;
        let defaults = self.analysis.scopes[self.scope].separate_body;
        if let Some(params) = params {
            simple = params.rest.is_none()
                && params.items.iter().all(|p| {
                    p.initializer.is_none()
                        && matches!(p.pattern, BindingPattern::BindingIdentifier(_))
                });
            for p in &params.items {
                patterns.push((&p.pattern, p.initializer.as_deref()));
            }
            if let Some(r) = &params.rest {
                rest = patterns.len() as f64;
                patterns.push((&r.rest.argument, None));
            }
            for (i, (pattern, _)) in patterns.iter().enumerate() {
                param_names.push(if simple {
                    binding_id(pattern)?.to_owned()
                } else {
                    format!("[param:{i}]")
                });
            }
            if !simple {
                self.name_counter = patterns.len();
            }
            for n in param_names.iter().rev() {
                self.lit(n.as_str());
            }
            self.int(patterns.len() as i32);
        } else if self.root != 0 {
            self.lit("[fieldName]");
            self.int(1);
        } else {
            self.int(0);
            if !self.options.with_strict
                && !(self.options.runtime_eval && self.analysis.scopes[0].strict)
            {
                kind = if self.options.runtime_eval {
                    fn_type::EVAL_SOURCE_FILE_IN_PLACE
                } else {
                    fn_type::SOURCE_FILE_IN_PLACE
                };
            }
        }
        self.int(i32::from(simple));
        self.int(i32::from(defaults));
        self.lit(rest);
        self.variables();
        self.int(kind as i32);
        self.int(i32::from(self.analysis.scopes[self.scope].strict));
        self.enter(ENTER_FUNCTION);
        if !simple {
            self.internal = false;
            for ((pattern, init), name) in patterns.iter().zip(&param_names) {
                self.initialize(pattern, var_type::PARAMETER, *init, |g| {
                    g.reference(name, g.span);
                    g.op(GET);
                    Ok(())
                })?;
            }
            self.internal = true;
        }
        if let Some(body_scope) = self.analysis.scopes[self.root].body_scope {
            self.scope = body_scope;
            let frame = &self.analysis.scopes[self.root];
            let copies: Vec<_> = self.analysis.scopes[self.scope]
                .bindings
                .iter()
                .filter_map(|(name, kind)| {
                    if *kind == var_type::VAR
                        && ((frame.ordinary && name == "arguments")
                            || frame
                                .bindings
                                .iter()
                                .any(|(n, k)| n == name && *k == var_type::PARAMETER))
                    {
                        Some(name.clone())
                    } else {
                        None
                    }
                })
                .collect();
            for name in &copies {
                self.reference(name, self.span);
                self.op(GET);
            }
            self.variables();
            self.enter(ENTER_BODY_SCOPE);
            for name in copies.iter().rev() {
                let index = self.analysis.scopes[self.scope]
                    .bindings
                    .iter()
                    .rev()
                    .position(|(n, _)| n == name)
                    .unwrap();
                self.int(0);
                self.int(index as i32);
                self.op(SET_INITIALIZED_STATIC);
                self.op(POP);
            }
        }
        for statement in body {
            let mut s = statement;
            while let Statement::LabeledStatement(label) = s {
                s = &label.body;
            }
            let function = match s {
                Statement::FunctionDeclaration(f) => Some(f),
                #[cfg(feature = "modules")]
                Statement::ExportDeclaration(d) => {
                    if let Declaration::FunctionDeclaration(f) = &d.declaration {
                        Some(f)
                    } else {
                        None
                    }
                }
                #[cfg(feature = "modules")]
                Statement::ExportDefaultDeclaration(d) => {
                    if let ExportDefaultDeclarationKind::FunctionDeclaration(f) = &d.declaration {
                        Some(f)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(f) = function {
                let name = f.id.as_ref().map_or("*default*", |n| n.name.as_str());
                if self.root == 0 && self.options.runtime_eval && !self.analysis.scopes[0].strict {
                    self.lit(name);
                    self.op(RESOLVE_FUNCTION_VAR);
                    self.lit(name);
                } else {
                    self.reference(name, self.span);
                }
                self.define(
                    f.node_id.get(),
                    Some(if f.id.is_none() { "default" } else { name }),
                );
                self.op(SET);
                self.op(POP);
            }
        }
        #[cfg(feature = "modules")]
        if self.root == 0 {
            let pc = self.out.pc() as u32;
            if let Some(m) = &mut self.out.program.module {
                m.body_offset = pc;
            }
        }
        #[cfg(feature = "function-table")]
        if self.options.preserve_runtime_binding_names {
            self.places.push((entry, self.out.pc()));
        }
        self.out.bind(place.body);
        self.internal = false;
        let span = self.span;
        let resources = self.resource_block(body);
        for d in dirs {
            // The zero-width directive supplies inherited strictness only.
            if d.span.is_empty() {
                continue;
            }
            self.span = d.expression.span;
            self.lit(Literal::String(d.expression.value.encode_utf16().collect()));
            self.span = d.span;
            self.complete();
        }
        self.span = span;
        for s in body {
            self.statement(s)?;
        }
        if let Some(r) = resources {
            self.end_finally(r, true, None);
        }
        if let Some(expr) = concise {
            if matches!(
                nodes.kind(id),
                AstKind::PropertyDefinition(_) | AstKind::AccessorProperty(_)
            ) {
                match expr.without_parentheses() {
                    Expression::ArrowFunctionExpression(n) => {
                        self.reference("[fieldName]", self.span);
                        self.op(GET);
                        self.define(n.node_id.get(), None);
                    }
                    Expression::FunctionExpression(n) if n.id.is_none() => {
                        self.reference("[fieldName]", self.span);
                        self.op(GET);
                        self.define(n.node_id.get(), None);
                    }
                    Expression::ClassExpression(c) if c.id.is_none() => {
                        self.reference("[fieldName]", self.span);
                        self.op(GET);
                        self.class_value(c, None, true)?;
                        self.op(SWAP);
                        self.op(POP);
                    }
                    _ => self.expr(expr)?,
                }
            } else {
                self.expr(expr)?;
            }
        } else if matches!(
            nodes.kind(id),
            AstKind::PropertyDefinition(_) | AstKind::AccessorProperty(_)
        ) {
            self.op(UNDEFINED_LITERAL);
        }
        self.internal = true;
        if concise.is_none()
            && !matches!(
                nodes.kind(id),
                AstKind::PropertyDefinition(_) | AstKind::AccessorProperty(_)
            )
        {
            self.op(UNDEFINED_LITERAL);
        }
        self.op(RETURN);
        Ok(())
    }
}
