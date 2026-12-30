//! Emit each function into a single program. Labels are resolved after the last segment.
mod expressions;
mod functions;
mod references;
mod statements;
use oxc_syntax::number::ToJsString;
mod chains;
use chains::ChainUse;
mod loops;
use loops::Region;
mod bindings;
mod classes;
use crate::analysis::{analyze, binding_id, function_span, Analysis};
use crate::{
    encoding::{Encoder, Label, Literal},
    CompileError, CompileOptions, Program,
};
use flat_js_bytecode::{fn_type, op::*, var_type};
use oxc_ast::ast::*;
use oxc_ast::AstKind;
use oxc_semantic::AstNodes;
use oxc_span::{GetSpan, Span};
use oxc_syntax::node::NodeId;
use oxc_syntax::operator::{BinaryOperator, LogicalOperator, UnaryOperator};

type Result<T = ()> = std::result::Result<T, CompileError>;

struct Target {
    name: Option<String>,
    exit: Label,
    next: Option<Label>,
    outside: usize,
    inside: usize,
}
struct Generator<'a> {
    out: Encoder,
    options: CompileOptions,
    source: crate::offsets::Source<'a>,
    #[cfg(feature = "annexb")]
    call_targets: &'a [usize],
    span: Span,
    internal: bool,
    targets: Vec<Target>,
    regions: Vec<Region>,

    analysis: Analysis,
    scope: usize,
    root: usize,
    async_generator: bool,
    strict_changes: usize,
    class_spans: Vec<u32>,
    #[cfg(feature = "function-table")]
    places: Vec<(usize, usize)>,
    with_depth: usize,
    outer_with: bool,
    offsets: crate::offsets::Offsets,
    try_depth: usize,
    name_counter: usize,
    temp_base: usize,
    shift: i32,
    temp_depth: i32,
    range: bool,
    #[cfg(feature = "debug-info")]
    lines: Vec<usize>,
}

fn unsupported(node: &impl GetSpan, construct: &'static str) -> CompileError {
    CompileError::Unsupported {
        offset: node.span().start,
        construct,
    }
}

pub fn script(
    nodes: &AstNodes,
    source: &str,
    options: CompileOptions,
    escapes: &[usize],
    call_targets: &[usize],
) -> Result<Program> {
    let mut out = Encoder::default();
    let analysis = analyze(nodes, options, &mut out)?;
    #[cfg(feature = "modules")]
    let mut analysis = analysis;
    #[cfg(feature = "modules")]
    if options.module_body {
        let AstKind::Program(ast) = nodes.kind(NodeId::ROOT) else {
            unreachable!()
        };
        let mut m = crate::module::Module::collect(ast)?;
        m.has_await = nodes.iter_enumerated().any(|(id, node)| {
            let scope = analysis.scope_at[&id];
            analysis.scopes[scope].owner == 0
                && match node.kind() {
                    AstKind::AwaitExpression(_) => true,
                    AstKind::ForOfStatement(f) => f.r#await,
                    AstKind::VariableDeclaration(v) => {
                        v.kind == VariableDeclarationKind::AwaitUsing
                    }
                    _ => false,
                }
        });
        analysis.binds_undefined |= m.imports.iter().any(|(name, _)| name == "undefined");
        out.program.module = Some(m);
    }
    #[cfg(feature = "annexb")]
    for &end in call_targets {
        let valid = nodes.iter_enumerated().any(|(id, n)| {
            let AstKind::StaticMemberExpression(m) = n.kind() else {
                return false;
            };
            if m.object.span().end as usize != end || analysis.scopes[analysis.scope_at[&id]].strict
            {
                return false;
            }
            let Expression::CallExpression(c) = &m.object else {
                return false;
            };
            if c.optional || matches!(c.callee, Expression::Super(_)) {
                return false;
            }
            use oxc_syntax::operator::AssignmentOperator::*;
            match nodes.parent_kind(id) {
                AstKind::AssignmentExpression(a) => {
                    !matches!(a.operator, LogicalAnd | LogicalOr | LogicalNullish)
                }
                AstKind::ForOfStatement(_)
                | AstKind::ForInStatement(_)
                | AstKind::UpdateExpression(_) => true,
                _ => false,
            }
        });
        if !valid {
            return Err(crate::syntax_error(
                source,
                escapes,
                call_targets,
                end,
                "Invalid left-hand side in assignment".into(),
            ));
        }
    }
    let AstKind::Program(program) = nodes.kind(NodeId::ROOT) else {
        unreachable!()
    };
    let mut g = Generator {
        out,
        analysis,
        options,
        source: crate::offsets::Source {
            text: source,
            comments: &program.comments,
        },
        #[cfg(feature = "annexb")]
        call_targets,
        span: Span::new(0, source.len() as u32),
        internal: true,
        scope: 0,
        root: 0,
        async_generator: false,
        strict_changes: 0,
        name_counter: 0,
        temp_base: 0,
        shift: 0,
        temp_depth: 0,
        class_spans: vec![],
        #[cfg(feature = "function-table")]
        places: vec![],
        with_depth: 0,
        outer_with: false,
        offsets: crate::offsets::Offsets::new(source, escapes, call_targets),
        try_depth: 0,
        targets: vec![],
        regions: vec![],
        #[cfg(feature = "debug-info")]
        range: options.range || options.debug,
        #[cfg(not(feature = "debug-info"))]
        range: false,
        #[cfg(feature = "debug-info")]
        lines: if options.range {
            std::iter::once(0)
                .chain(source.match_indices('\n').map(|(i, _)| i + 1))
                .collect()
        } else {
            vec![]
        },
    };
    for id in g.analysis.roots.clone() {
        g.segment(nodes, id)?;
    }
    #[cfg(feature = "function-table")]
    if options.preserve_runtime_binding_names && !options.module_body {
        g.out.program.functions = Some(crate::fn_table::describe(
            nodes,
            &g.analysis,
            g.source,
            &g.offsets,
            &g.places,
        ));
    }
    g.class_spans.append(&mut g.out.program.spans);
    g.out.program.spans = g.class_spans;
    Ok(g.out.finish())
}

impl Generator<'_> {
    fn utf16(&self, pos: u32) -> u32 {
        self.offsets.get(pos)
    }
    fn variables(&mut self) {
        let root = &self.analysis.scopes[self.root];
        let keep = self.range
            || self.options.preserve_runtime_binding_names
            || self.options.eval_mode
            || root.tainted
            || root.in_with
            || (self.scope == 0 && !self.options.with_strict);
        let vars = self.analysis.scopes[self.scope].bindings.clone();
        for (name, kind) in &vars {
            self.lit(
                if keep
                    || self.analysis.preserved.contains(&(self.root, name.clone()))
                    || name == "arguments"
                    || name.starts_with('[')
                    || matches!(*kind, var_type::FUNCTION | var_type::PARAMETER)
                {
                    name.as_str()
                } else {
                    flat_js_bytecode::STATIC_SLOT_NAMELESS
                },
            );
            self.int(*kind);
        }
        self.int(vars.len() as i32);
    }
    fn enter(&mut self, code: i32) {
        #[cfg(feature = "debug-info")]
        if self.range {
            let frame = &self.analysis.scopes[self.scope];
            let mut names: Vec<_> = frame.bindings.iter().map(|(s, _)| s.clone()).collect();
            if frame.ordinary {
                for n in ["[this]", "[newTarget]", "arguments"] {
                    if !names.iter().any(|s| s == n) {
                        names.push(n.into());
                    }
                }
            }
            if !names.is_empty() {
                self.out
                    .program
                    .scope_debug_map
                    .push((self.out.pc() as u32, names));
            }
        }
        self.op(code);
    }
    fn define(&mut self, id: NodeId, name: Option<&str>) {
        let p = self.analysis.places[&id];
        if let Some(name) = name {
            self.lit(name);
        }
        self.int(p.length);
        self.offset(p.entry);
        self.offset(p.body);
        self.out.immediate(p.kind as i32);
        self.stamp(true);
        self.op(DEFINE_FUNCTION);
    }
    fn named(&mut self, expr: &Expression, name: &str) -> Result {
        match expr.without_parentheses() {
            Expression::ClassExpression(c) if c.id.is_none() => {
                self.class_value(c, Some(name), false)?
            }
            Expression::ArrowFunctionExpression(n) => self.define(n.node_id.get(), Some(name)),
            Expression::FunctionExpression(n) if n.id.is_none() => {
                self.define(n.node_id.get(), Some(name))
            }
            _ => return self.expr(expr),
        }
        Ok(())
    }
    fn access(&self, name: &str) -> Option<(i32, i32, bool)> {
        if self.options.eval_mode || self.analysis.scopes[self.root].tainted {
            return None;
        }
        let mut at = self.scope;
        let mut depth = self.shift;
        loop {
            let scope = &self.analysis.scopes[at];
            if scope.boundary {
                return None;
            }
            if !self.analysis.catch_names.is_empty()
                && self.analysis.catch_names.contains(&(at, name.to_owned()))
            {
                return None;
            }
            if at == 0 && !self.options.with_strict {
                return None;
            }
            if let Some((index, (_, kind))) = scope
                .bindings
                .iter()
                .rev()
                .enumerate()
                .find(|(_, (s, _))| s == name)
            {
                return Some((depth, index as i32, *kind == var_type::VAR));
            }
            if (scope.ordinary && name == "arguments") || scope.tainted {
                return None;
            }
            if at == scope.owner
                || self.analysis.scopes[scope.owner].body_scope == Some(at)
                || !scope.bindings.is_empty()
            {
                depth += 1;
            }
            depth += scope.hidden;
            at = scope.parent?;
        }
    }
    fn slot(&mut self, (depth, index, _): (i32, i32, bool)) {
        self.int(depth);
        self.int(index);
    }
    fn get(&mut self, name: &str, span: Span) {
        if let Some(a) = self.access(name) {
            self.slot(a);
            self.op(if a.2 {
                GET_STATIC_UNCHECKED
            } else {
                GET_STATIC
            });
        } else {
            self.reference(name, span);
            self.op(GET);
        }
    }
    #[cfg(feature = "debug-info")]
    fn position(&self, at: u32) -> [u32; 2] {
        let row = self.lines.partition_point(|&i| i <= at as usize) - 1;
        [
            row as u32,
            self.utf16(at) - self.utf16(self.lines[row] as u32),
        ]
    }
    fn stamp(&mut self, _internal: bool) {
        #[cfg(feature = "debug-info")]
        if self.options.range {
            let [r, c] = self.position(self.span.start);
            let [s, d] = self.position(self.span.end);
            let pc = self.out.pc();
            self.out.program.source_map.resize(pc, [r, c, s, d]);
            self.out
                .program
                .internals
                .resize(pc, self.internal || _internal);
        }
    }
    fn op(&mut self, code: i32) {
        self.out.op(code);
        self.stamp(matches!(
            code,
            DE_TDZ
                | FREEZE_VARIABLE
                | NEXT_ENTRY
                | POP
                | DUPLICATE_SECOND
                | SWAP
                | JUMP
                | JUMP_IF
                | JUMP_IF_NOT
                | JUMP_IF_AND_KEEP
                | JUMP_IF_NOT_AND_KEEP
        ));
    }
    fn int(&mut self, n: i32) {
        self.out.immediate(n);
        self.stamp(false);
    }
    fn lit(&mut self, value: impl Into<Literal>) {
        self.out.literal(value);
        self.stamp(false);
    }
    fn offset(&mut self, id: Label) {
        self.out.offset(id);
        self.stamp(true);
    }
    fn complete(&mut self) {
        if self.options.eval_mode {
            self.op(SET_EVAL_RESULT);
        }
        self.op(POP);
    }
    fn reference(&mut self, name: &str, span: Span) {
        let old = self.span;
        self.span = span;
        self.op(GET_RECORD);
        self.lit(name);
        self.span = old;
    }
}

fn static_variant(code: i32, unchecked: bool) -> i32 {
    match (code, unchecked) {
        (B_PLUS_EQUAL, true) => B_PLUS_EQUAL_STATIC_UNCHECKED,
        (B_PLUS_EQUAL, false) => B_PLUS_EQUAL_STATIC,
        (B_MINUS_EQUAL, true) => B_MINUS_EQUAL_STATIC_UNCHECKED,
        (B_MINUS_EQUAL, false) => B_MINUS_EQUAL_STATIC,
        (B_SLASH_EQUAL, true) => B_SLASH_EQUAL_STATIC_UNCHECKED,
        (B_SLASH_EQUAL, false) => B_SLASH_EQUAL_STATIC,
        (B_ASTERISK_EQUAL, true) => B_ASTERISK_EQUAL_STATIC_UNCHECKED,
        (B_ASTERISK_EQUAL, false) => B_ASTERISK_EQUAL_STATIC,
        (B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL, true) => {
            B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC_UNCHECKED
        }
        (B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL, false) => {
            B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC
        }
        (PREFIX_PLUS_PLUS, true) => PREFIX_PLUS_PLUS_STATIC_UNCHECKED,
        (PREFIX_PLUS_PLUS, false) => PREFIX_PLUS_PLUS_STATIC,
        (PREFIX_MINUS_MINUS, true) => PREFIX_MINUS_MINUS_STATIC_UNCHECKED,
        (PREFIX_MINUS_MINUS, false) => PREFIX_MINUS_MINUS_STATIC,
        (POST_FIX_PLUS_PLUS, true) => POST_FIX_PLUS_PLUS_STATIC_UNCHECKED,
        (POST_FIX_PLUS_PLUS, false) => POST_FIX_PLUS_PLUS_STATIC,
        (POST_FIX_MINUS_MINUS, true) => POST_FIX_MINUS_MINUS_STATIC_UNCHECKED,
        (POST_FIX_MINUS_MINUS, false) => POST_FIX_MINUS_MINUS_STATIC,
        _ => unreachable!(),
    }
}
