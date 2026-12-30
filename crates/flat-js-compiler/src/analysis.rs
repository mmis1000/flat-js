//! Record lexical parents and runtime slots in source order. The VM numbers slots in reverse.
use crate::{
    encoding::{Encoder, Label},
    CompileError, CompileOptions,
};
use flat_js_bytecode::{fn_type as f, var_type as v};
use oxc_ast::{ast::*, AstKind};
use oxc_semantic::AstNodes;
use oxc_span::{GetSpan, Span};
use oxc_syntax::node::NodeId;
use std::collections::HashMap;

pub type Bindings = Vec<(String, i32)>;

#[derive(Clone, Copy)]
pub struct Place {
    pub entry: Label,
    pub body: Label,
    pub length: i32,
    pub kind: u8,
}

pub fn parameter_expressions(p: &BindingPattern) -> bool {
    match p {
        BindingPattern::AssignmentPattern(_) => true,
        BindingPattern::ObjectPattern(o) => o
            .properties
            .iter()
            .any(|b| b.key.is_expression() || parameter_expressions(&b.value)),
        BindingPattern::ArrayPattern(a) => a
            .elements
            .iter()
            .filter_map(|p| p.as_binding_pattern())
            .any(parameter_expressions),
        _ => false,
    }
}
pub fn has_defaults(params: &FormalParameters) -> bool {
    params
        .items
        .iter()
        .any(|p| p.initializer.is_some() || parameter_expressions(&p.pattern))
        || params
            .rest
            .as_ref()
            .is_some_and(|r| parameter_expressions(&r.rest.argument))
}

pub struct Scope {
    pub self_name: Option<String>,
    pub body_scope: Option<usize>,
    pub separate_body: bool,
    pub parent: Option<usize>,
    pub owner: usize,
    pub bindings: Bindings,
    pub tainted: bool,
    pub strict: bool,
    pub ordinary: bool,
    pub in_with: bool,
    pub boundary: bool,
    pub hidden: i32,
}

impl Scope {
    fn add(&mut self, name: &str, kind: i32) {
        if self.self_name.as_deref() == Some(name) {
            self.self_name = None;
            if let Some((_, current)) = self.bindings.iter_mut().find(|(s, _)| s == name) {
                *current = kind;
                return;
            }
        }
        if let Some((_, previous)) = self.bindings.iter_mut().find(|(s, _)| s == name) {
            if kind != v::VAR || !matches!(*previous, v::PARAMETER | v::FUNCTION) {
                *previous = kind;
            }
        } else {
            self.bindings.push((name.into(), kind));
        }
    }
}

pub struct Analysis {
    pub scopes: Vec<Scope>,
    pub scope_at: HashMap<NodeId, usize>,
    pub places: HashMap<NodeId, Place>,
    pub roots: Vec<NodeId>,
    pub block_functions: HashMap<usize, Vec<(String, NodeId)>>,
    pub hoisted: std::collections::HashSet<NodeId>,
    pub if_blocks: HashMap<NodeId, usize>,
    pub binds_undefined: bool,
    pub catches: std::collections::HashSet<usize>,
    pub catch_names: std::collections::HashSet<(usize, String)>,
    pub preserved: std::collections::HashSet<(usize, String)>,
}

pub fn binding_id<'a>(pattern: &'a BindingPattern) -> Result<&'a str, CompileError> {
    match pattern {
        BindingPattern::BindingIdentifier(id) => Ok(id.name.as_str()),
        _ => Err(CompileError::Unsupported {
            offset: pattern.span().start,
            construct: "binding pattern",
        }),
    }
}

fn kind_for(function: &Function, parent: AstKind) -> u8 {
    if matches!(
        parent,
        AstKind::ObjectMethodProperty(_) | AstKind::MethodDefinition(_)
    ) {
        return match parent {
            AstKind::ObjectMethodProperty(m) if m.kind == ObjectMethodKind::Get => f::GET_ACCESSOR,
            AstKind::ObjectMethodProperty(m) if m.kind == ObjectMethodKind::Set => f::SET_ACCESSOR,
            AstKind::MethodDefinition(m) if m.kind == MethodDefinitionKind::Get => f::GET_ACCESSOR,
            AstKind::MethodDefinition(m) if m.kind == MethodDefinitionKind::Set => f::SET_ACCESSOR,
            AstKind::MethodDefinition(m) if m.kind == MethodDefinitionKind::Constructor => {
                f::CONSTRUCTOR
            }
            _ => match (function.r#async, function.generator) {
                (true, true) => f::ASYNC_GENERATOR_METHOD,
                (true, false) => f::ASYNC_METHOD,
                (false, true) => f::GENERATOR_METHOD,
                _ => f::METHOD_DECLARATION,
            },
        };
    }
    match (
        function.r#async,
        function.generator,
        function.is_declaration(),
    ) {
        (true, true, true) => f::ASYNC_GENERATOR_DECLARATION,
        (true, true, false) => f::ASYNC_GENERATOR_EXPRESSION,
        (false, true, true) => f::GENERATOR_DECLARATION,
        (false, true, false) => f::GENERATOR_EXPRESSION,
        (true, false, true) => f::ASYNC_FUNCTION_DECLARATION,
        (true, false, false) => f::ASYNC_FUNCTION_EXPRESSION,
        (_, _, true) => f::FUNCTION_DECLARATION,
        (_, _, false) => f::FUNCTION_EXPRESSION,
    }
}

pub fn function_span(nodes: &AstNodes, id: NodeId) -> Span {
    match nodes.parent_kind(id) {
        AstKind::ObjectMethodProperty(p) if p.value.node_id.get() == id => p.span,
        AstKind::MethodDefinition(m) if m.value.node_id.get() == id => m.span,
        _ => nodes.kind(id).span(),
    }
}

pub fn analyze(
    nodes: &AstNodes,
    options: CompileOptions,
    out: &mut Encoder,
) -> Result<Analysis, CompileError> {
    let mut a = Analysis {
        scopes: vec![],
        scope_at: HashMap::new(),
        places: HashMap::new(),
        roots: vec![],
        block_functions: HashMap::new(),
        if_blocks: HashMap::new(),
        hoisted: Default::default(),
        binds_undefined: false,
        preserved: Default::default(),
        catch_names: Default::default(),
        catches: Default::default(),
    };
    let mut candidates = vec![];
    for (id, node) in nodes.iter_enumerated() {
        let parent = nodes.parent_id(id);
        let mut scope = if id == NodeId::ROOT {
            0
        } else {
            a.scope_at[&parent]
        };
        let kind = node.kind();
        // The reference compiler stops before resolving the statement directly under `with`.
        // Inner blocks and functions still have statically accessible local bindings.
        let with_body =
            matches!(nodes.kind(parent),AstKind::WithStatement(w) if w.body.span()==kind.span());
        if with_body {
            let frame = &a.scopes[scope];
            let idx = a.scopes.len();
            a.scopes.push(Scope {
                self_name: None,
                body_scope: None,
                separate_body: false,
                parent: Some(scope),
                owner: frame.owner,
                bindings: vec![],
                strict: frame.strict,
                tainted: false,
                ordinary: false,
                in_with: true,
                boundary: true,
                hidden: 0,
            });
            scope = idx;
        }
        // Field initializers run as functions. Their decorators and computed keys
        // run in the enclosing class, including any nested function expressions.
        let outside = match nodes.kind(parent) {
            AstKind::PropertyDefinition(p) => {
                matches!(kind, AstKind::Decorator(_)) || p.key.span() == kind.span()
            }
            AstKind::AccessorProperty(p) => {
                matches!(kind, AstKind::Decorator(_)) || p.key.span() == kind.span()
            }
            AstKind::SwitchStatement(sw) => sw.discriminant.span() == kind.span(),
            _ => false,
        };
        if outside {
            scope = a.scopes[scope].parent.unwrap();
        }
        // The discriminant and all cases share one hidden switch value.
        if matches!(kind, AstKind::SwitchStatement(_)) {
            let frame = &a.scopes[scope];
            let idx = a.scopes.len();
            a.scopes.push(Scope {
                self_name: None,
                body_scope: None,
                separate_body: false,
                parent: Some(scope),
                owner: frame.owner,
                bindings: vec![],
                strict: frame.strict,
                tainted: false,
                ordinary: false,
                in_with: false,
                boundary: false,
                hidden: 1,
            });
            scope = idx;
        }
        if id != NodeId::ROOT
            && a.scopes[scope].separate_body
            && (matches!(kind, AstKind::FunctionBody(_))
                || (matches!(nodes.kind(parent), AstKind::ArrowFunctionExpression(_))
                    && !matches!(kind, AstKind::FormalParameters(_))))
        {
            scope = a.scopes[scope].body_scope.unwrap();
        }
        let root = match kind {
            AstKind::Program(p) => Some((f::SOURCE_FILE, None, Some(&p.directives))),
            AstKind::Function(n) => {
                if n.is_declaration() {
                    if let Some(name) = &n.id {
                        #[cfg(not(feature = "annexb"))]
                        if matches!(
                            nodes.kind(parent),
                            AstKind::IfStatement(_) | AstKind::LabeledStatement(_)
                        ) {
                            return Err(CompileError::Unsupported {
                                offset: n.span.start,
                                construct: "Annex B functions disabled",
                            });
                        }
                        #[cfg(feature = "annexb")]
                        if matches!(nodes.kind(parent), AstKind::IfStatement(_)) {
                            let idx = a.scopes.len();
                            let outer = &a.scopes[scope];
                            a.scopes.push(Scope {
                                self_name: None,
                                body_scope: None,
                                separate_body: false,
                                parent: Some(scope),
                                owner: outer.owner,
                                bindings: vec![],
                                strict: outer.strict,
                                tainted: false,
                                ordinary: false,
                                in_with: false,
                                boundary: false,
                                hidden: 0,
                            });
                            scope = idx;
                            a.if_blocks.insert(id, idx);
                        }
                        let owner = a.scopes[scope].owner;
                        let local = scope != owner && a.scopes[owner].body_scope != Some(scope);
                        let text = name.name.to_string();
                        if local {
                            let list = a.block_functions.entry(scope).or_default();
                            if let Some(prev) = list.iter_mut().find(|(n, _)| n == &text) {
                                prev.1 = id;
                            } else {
                                list.push((text.clone(), id));
                            }
                            if cfg!(feature = "annexb")
                                && !a.scopes[scope].strict
                                && !n.r#async
                                && !n.generator
                            {
                                candidates.push((id, scope, text.clone()));
                            }
                        }
                        a.preserved.insert((owner, text.clone()));
                        if a.scopes[scope].self_name.as_ref() == Some(&text) {
                            a.scopes[scope].self_name = None;
                        }
                        let vars = &mut a.scopes[scope].bindings;
                        vars.retain(|(s, _)| s != &text);
                        vars.push((text, if local { v::LET } else { v::FUNCTION }));
                    } else {
                        a.scopes[scope].add("*default*", v::FUNCTION);
                    }
                }
                let mut ty = match nodes.kind(parent) {
                    AstKind::MethodDefinition(m) if m.value.node_id.get() != id => {
                        kind_for(n, kind)
                    }
                    AstKind::ObjectMethodProperty(m) if m.value.node_id.get() != id => {
                        kind_for(n, kind)
                    }
                    _ => kind_for(n, nodes.kind(parent)),
                };
                if ty == f::CONSTRUCTOR
                    && a.scopes[scope].bindings.iter().any(|(n, _)| n == "[super]")
                {
                    ty = f::DERIVED_CONSTRUCTOR;
                }
                Some((
                    ty,
                    Some(n.params.as_ref()),
                    n.body.as_ref().map(|b| &b.directives),
                ))
            }
            AstKind::StaticBlock(_)
            | AstKind::PropertyDefinition(_)
            | AstKind::AccessorProperty(_) => Some((f::METHOD_DECLARATION, None, None)),
            AstKind::ArrowFunctionExpression(n) => Some((
                if n.r#async {
                    f::ASYNC_ARROW_FUNCTION
                } else {
                    f::ARROW_FUNCTION
                },
                Some(n.params.as_ref()),
                if let ArrowFunctionBody::FunctionBody(b) = &n.body {
                    Some(&b.directives)
                } else {
                    None
                },
            )),
            _ => None,
        };
        if root.is_some()
            || matches!(
                kind,
                AstKind::Class(_)
                    | AstKind::CatchClause(_)
                    | AstKind::BlockStatement(_)
                    | AstKind::ForStatement(_)
                    | AstKind::ForInStatement(_)
                    | AstKind::ForOfStatement(_)
                    | AstKind::SwitchStatement(_)
            )
        {
            let idx = a.scopes.len();
            let strict = if idx == 0 {
                options.with_strict
            } else {
                a.scopes[scope].strict
            };
            let mut frame = Scope {
                self_name: None,
                body_scope: None,
                separate_body: false,
                parent: (idx != 0).then_some(scope),
                owner: if root.is_some() {
                    idx
                } else {
                    a.scopes[scope].owner
                },
                bindings: vec![],
                tainted: false,
                strict,
                ordinary: matches!(
                    kind,
                    AstKind::Function(_)
                        | AstKind::PropertyDefinition(_)
                        | AstKind::AccessorProperty(_)
                        | AstKind::StaticBlock(_)
                ),
                in_with: false,
                boundary: with_body,
                hidden: 0,
            };
            if matches!(
                kind,
                AstKind::ForInStatement(_) | AstKind::ForOfStatement(_)
            ) {
                frame.add("[iter]", v::VAR);
                frame.add("[entry]", v::VAR);
            }
            if let AstKind::Class(c) = kind {
                frame.strict = true;
                for member in &c.body.body {
                    if let Some(PropertyKey::PrivateIdentifier(id)) = member.property_key() {
                        frame.add(&format!("[#{}]", id.name), v::CONST);
                    }
                }
                if c.r#type == ClassType::ClassDeclaration {
                    let n = c.id.as_ref().map_or("*default*", |id| id.name.as_str());
                    a.scopes[scope].add(n, v::LET);
                    a.preserved.insert((frame.owner, n.into()));
                }
                if let Some(id) = &c.id {
                    frame.add(id.name.as_str(), v::CONST);
                }
                if c.heritage.is_some() {
                    frame.add("[super]", v::VAR);
                }
            }
            if let Some((ty, params, directives)) = root {
                frame.strict |=
                    directives.is_some_and(|list| list.iter().any(|d| d.directive == "use strict"));
                if let AstKind::Function(n) = kind {
                    if n.is_declaration() {
                        if let Some(id) = &n.id {
                            a.preserved.insert((idx, id.name.to_string()));
                        }
                    }
                    if n.is_expression() && !(options.dynamic_function && scope == 0) {
                        if let Some(name) = &n.id {
                            frame.add(name.name.as_str(), v::FUNCTION);
                            frame.self_name = Some(name.name.to_string());
                        }
                    }
                }
                let mut length = 0;
                if let Some(params) = params {
                    frame.separate_body = has_defaults(params);
                    for p in &params.items {
                        for n in p.pattern.get_binding_identifiers() {
                            frame.add(n.name.as_str(), v::PARAMETER);
                        }
                    }
                    length = params
                        .items
                        .iter()
                        .take_while(|p| p.initializer.is_none())
                        .count() as i32;
                    if let Some(rest) = &params.rest {
                        for n in rest.rest.argument.get_binding_identifiers() {
                            frame.add(n.name.as_str(), v::PARAMETER);
                        }
                    }
                }
                a.roots.push(id);
                a.places.insert(
                    id,
                    Place {
                        entry: out.label(),
                        body: out.label(),
                        kind: ty,
                        length,
                    },
                );
            }
            let separate = frame.separate_body;
            if separate {
                frame.body_scope = Some(idx + 1);
                frame.hidden += 1;
            }
            a.scopes.push(frame);
            if separate {
                a.scopes.push(Scope {
                    self_name: None,
                    body_scope: None,
                    separate_body: false,
                    parent: Some(idx),
                    owner: idx,
                    bindings: vec![],
                    strict: a.scopes[idx].strict,
                    tainted: false,
                    ordinary: false,
                    in_with: false,
                    boundary: false,
                    hidden: 0,
                });
            }
            scope = idx;
        }
        a.scope_at.insert(id, scope);
        match kind {
            #[cfg(feature = "modules")]
            AstKind::ExportDefaultDeclaration(d) if d.declaration.is_expression() => {
                a.scopes[scope].add("*default*", v::CONST)
            }
            AstKind::CatchClause(h) => {
                if let Some(p) = &h.param {
                    for n in p.pattern.get_binding_identifiers() {
                        a.preserved
                            .insert((a.scopes[scope].owner, n.name.to_string()));
                    }
                    if let Ok(n) = binding_id(&p.pattern) {
                        a.catches.insert(scope);
                        a.scopes[scope].add(n, v::VAR);
                    } else {
                        a.scopes[scope].hidden = if p.pattern.get_binding_identifiers().is_empty() {
                            1
                        } else {
                            2
                        };
                        for n in p.pattern.get_binding_identifiers() {
                            a.catch_names.insert((scope, n.name.to_string()));
                        }
                    }
                }
            }
            AstKind::UnaryExpression(expr)
                if expr.operator == oxc_syntax::operator::UnaryOperator::Delete =>
            {
                if let Expression::Identifier(id) = expr.argument.without_parentheses() {
                    let mut at = Some(scope);
                    while let Some(index) = at {
                        let owner = a.scopes[index].owner;
                        a.preserved.insert((owner, id.name.to_string()));
                        at = a.scopes[owner].parent;
                    }
                }
            }
            AstKind::AssignmentExpression(expr) => {
                use oxc_syntax::operator::AssignmentOperator::*;
                if matches!(expr.operator, LogicalAnd | LogicalOr | LogicalNullish)
                    || expr.left.as_simple_assignment_target().is_none()
                {
                    let mut names = vec![];
                    assigned(&expr.left, &mut names);
                    for name in names {
                        let mut at = Some(scope);
                        while let Some(index) = at {
                            let owner = a.scopes[index].owner;
                            a.preserved.insert((owner, name.clone()));
                            at = a.scopes[owner].parent;
                        }
                    }
                }
            }
            AstKind::VariableDeclaration(decl) => {
                let kind = match decl.kind {
                    VariableDeclarationKind::Var => v::VAR,
                    VariableDeclarationKind::Let => v::LET,
                    _ => v::CONST,
                };
                let owner = a.scopes[scope].owner;
                let dest = if kind == v::VAR {
                    a.scopes[owner].body_scope.unwrap_or(owner)
                } else {
                    scope
                };
                for d in &decl.declarations {
                    for n in d.id.get_binding_identifiers() {
                        a.scopes[dest].add(n.name.as_str(), kind);
                        if !matches!(d.id, BindingPattern::BindingIdentifier(_)) {
                            a.preserved.insert((owner, n.name.to_string()));
                        }
                    }
                }
            }
            AstKind::CallExpression(call) if matches!(call.callee.without_parentheses(),Expression::Identifier(n) if n.name=="eval") =>
            {
                let mut at = Some(scope);
                while let Some(i) = at {
                    let owner = a.scopes[i].owner;
                    a.scopes[owner].tainted = true;
                    at = a.scopes[owner].parent;
                }
            }
            AstKind::WithStatement(_) => {
                let mut at = Some(scope);
                while let Some(i) = at {
                    a.scopes[i].in_with = true;
                    at = a.scopes[i].parent;
                }
            }
            _ => (),
        }
    }
    'hoist: for (id, scope, name) in candidates {
        let owner = a.scopes[scope].owner;
        let target = a.scopes[owner].body_scope.unwrap_or(owner);
        let mut at = a.scopes[scope].parent;
        while let Some(i) = at {
            if a.scopes[i]
                .bindings
                .iter()
                .any(|(n, k)| n == &name && matches!(*k, v::LET | v::CONST | v::PARAMETER))
                || a.catch_names.contains(&(i, name.clone()))
            {
                continue 'hoist;
            }
            if i == owner {
                break;
            }
            at = a.scopes[i].parent;
        }
        let prev = a.scopes[target]
            .bindings
            .iter()
            .find(|(n, _)| n == &name)
            .map(|(_, k)| *k);
        if name == "arguments" && a.scopes[owner].ordinary && prev != Some(v::FUNCTION) {
            continue;
        }
        a.hoisted.insert(id);
        if name == "arguments" && owner != 0 && !a.scopes[owner].ordinary {
            continue;
        }
        if prev.is_none() {
            a.scopes[target].add(
                &name,
                if target == 0 {
                    v::BLOCK_FUNCTION
                } else {
                    v::VAR
                },
            );
        }
    }
    a.roots.sort_by_key(|&id| {
        let span = function_span(nodes, id);
        (id != NodeId::ROOT, span.start, std::cmp::Reverse(span.end))
    });
    a.binds_undefined = a
        .scopes
        .iter()
        .any(|s| s.bindings.iter().any(|(n, _)| n == "undefined"));
    Ok(a)
}

fn assigned(target: &AssignmentTarget, names: &mut Vec<String>) {
    match target {
        AssignmentTarget::AssignmentTargetIdentifier(id) => names.push(id.name.to_string()),
        AssignmentTarget::ArrayAssignmentTarget(a) => {
            for item in &a.elements {
                if let Some(child) = item.as_assignment_target() {
                    assigned(child, names);
                }
            }
            if let Some(rest) = &a.rest {
                assigned(&rest.target, names);
            }
        }
        AssignmentTarget::ObjectAssignmentTarget(o) => {
            for p in &o.properties {
                match p {
                    AssignmentTargetProperty::AssignmentTargetPropertyIdentifier(p) => {
                        names.push(p.binding.name.to_string())
                    }
                    AssignmentTargetProperty::AssignmentTargetPropertyProperty(p) => {
                        if let Some(t) = p.binding.as_assignment_target() {
                            assigned(t, names);
                        }
                    }
                }
            }
            if let Some(rest) = &o.rest {
                assigned(&rest.target, names);
            }
        }
        _ => (),
    }
}
