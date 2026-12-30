//! Context supplied by the caller of direct eval.
use crate::{CompileError, CompileOptions, Program};
use flat_js_bytecode::eval_flag as flag;
use oxc_ast::{ast::*, AstKind};
use oxc_semantic::AstNodes;

#[derive(Default, Clone, Copy)]
pub struct EvalContext<'a> {
    pub flags: u32,
    pub private_names: &'a [String],
    pub body_start: usize,
}

/// Compile a direct or indirect eval, or a dynamic function with an explicit body offset.
pub fn compile_eval(
    units: &[u16],
    ctx: EvalContext,
    options: CompileOptions,
) -> Result<Program, CompileError> {
    compile_with_resolver(units, ctx, options, |_| false)
}

/// Consult the VM for private names without scanning or decoding its scope chain on the host.
pub fn compile_with_resolver(
    units: &[u16],
    ctx: EvalContext,
    options: CompileOptions,
    mut private: impl FnMut(&str) -> bool,
) -> Result<Program, CompileError> {
    let options = CompileOptions {
        module_body: false,
        with_strict: ctx.flags & flag::STRICT != 0,
        runtime_eval: ctx.flags & flag::RUNTIME_EVAL != 0,
        dynamic_function: ctx.body_start != 0,
        ..options
    };
    if ctx.body_start != 0 {
        check_dynamic(units, ctx.body_start)?;
    }
    crate::from_units(units, options, ctx, &mut private)
}

fn check_dynamic(units: &[u16], body: usize) -> Result<(), CompileError> {
    let invalid = || CompileError::Syntax {
        message: "Unexpected end of the parameters or body of a function".into(),
        line: 1,
        column: 1,
    };
    let first = units
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, u)| **u == 40)
        .map(|(i, _)| i + 1)
        .ok_or_else(invalid)?;
    if body < first + 5 || body + 3 > units.len() {
        return Err(invalid());
    }
    for (left, right) in [(body, units.len() - 3), (first, body - 5)] {
        let source = String::from_utf16_lossy(&[&units[..left], &units[right..]].concat());
        let arena = oxc_allocator::Allocator::default();
        let parsed =
            oxc_parser::Parser::new(&arena, &source, oxc_span::SourceType::script()).parse();
        if !parsed.diagnostics.is_empty() || parsed.program.body.len() != 1 {
            return Err(invalid());
        }
        let Statement::ExpressionStatement(stmt) = &parsed.program.body[0] else {
            return Err(invalid());
        };
        let Expression::FunctionExpression(f) = stmt.expression.without_parentheses() else {
            return Err(invalid());
        };
        if f.span.start != 1 || f.span.end as usize != source.len() - 1 {
            return Err(invalid());
        }
    }
    Ok(())
}

fn at_top(nodes: &AstNodes, id: oxc_syntax::node::NodeId) -> bool {
    !nodes.ancestor_kinds(id).any(|n| {
        matches!(
            n,
            AstKind::Function(_)
                | AstKind::StaticBlock(_)
                | AstKind::PropertyDefinition(_)
                | AstKind::AccessorProperty(_)
        )
    })
}

impl EvalContext<'_> {
    pub(crate) fn allows(
        self,
        message: &str,
        offset: usize,
        nodes: &AstNodes,
        private: &mut impl FnMut(&str) -> bool,
    ) -> bool {
        if message == "Unexpected new.target expression" {
            return self.flags & flag::NEW_TARGET != 0;
        }
        if message.starts_with("Private identifier '#") || message.starts_with("Private field '#") {
            let Some(name) = message.split('\'').nth(1) else {
                return false;
            };
            return self.private_names.iter().any(|n| n == name) || private(name);
        }
        if message.starts_with("'super' can only be referenced")
            || message.starts_with("Super calls are not permitted")
        {
            return nodes.iter_enumerated().any(|(id, n)| {
                let AstKind::Super(s) = n.kind() else {
                    return false;
                };
                if s.span.start as usize != offset || !at_top(nodes, id) {
                    return false;
                }
                let call = matches!(nodes.parent_kind(id), AstKind::CallExpression(_));
                let required = if call {
                    flag::SUPER_PROPERTY | flag::SUPER_CALL
                } else {
                    flag::SUPER_PROPERTY
                };
                self.flags & required == required
            });
        }
        false
    }
    pub(crate) fn check_arguments(self, nodes: &AstNodes) -> Option<usize> {
        if self.flags & flag::IN_CLASS_INITIALIZER == 0 {
            return None;
        }
        nodes.iter_enumerated().find_map(|(id, n)| match n.kind() {
            AstKind::IdentifierReference(r) if r.name == "arguments" && at_top(nodes, id) => {
                Some(r.span.start as usize)
            }
            _ => None,
        })
    }
}
