//! Native compiler for Flat JS.
mod encoding;
#[cfg(feature = "eval-context")]
pub mod eval;
#[cfg(feature = "function-table")]
mod fn_table;
mod offsets;
#[cfg(feature = "eval-context")]
pub use eval::{compile_eval, EvalContext};
#[cfg(not(feature = "eval-context"))]
#[derive(Default)]
struct EvalContext<'a>(std::marker::PhantomData<&'a ()>);
pub use encoding::Program;
mod analysis;
mod codegen;
#[cfg(feature = "modules")]
pub mod module;
#[cfg(any(feature = "wasm", feature = "cli"))]
pub mod wire;

/// Flags shared by all entry points. Prefer `compile_module` for module sources.
#[derive(Clone, Copy, Default)]
pub struct CompileOptions {
    pub module_body: bool,
    pub dynamic_function: bool,
    /// Retain statement completion values for the caller.
    pub eval_mode: bool,
    pub runtime_eval: bool,
    pub with_strict: bool,
    /// Preserve positional binding names and emit portable identities when available.
    pub preserve_runtime_binding_names: bool,
    #[cfg(feature = "debug-info")]
    /// Include zero-based UTF-16 source ranges and internal flags for each word.
    pub range: bool,
    #[cfg(feature = "debug-info")]
    /// Include scope names even when range tracking is disabled.
    pub debug: bool,
}

/// Syntax locations are one-based. Unsupported constructs carry the parser byte offset.
#[derive(Debug)]
pub enum CompileError {
    Syntax {
        message: String,
        line: u32,
        column: u32,
    },
    Unsupported {
        offset: u32,
        construct: &'static str,
    },
}

#[cfg(feature = "modules")]
/// Compile an ECMAScript module and collect its linkage information.
pub fn compile_module(source: &str, options: CompileOptions) -> Result<Program, CompileError> {
    compile_script(
        source,
        CompileOptions {
            module_body: true,
            with_strict: true,
            eval_mode: false,
            preserve_runtime_binding_names: true,
            ..options
        },
    )
}

/// Compile a UTF-8 source string. Each result owns its encoded words and metadata.
pub fn compile_script(source: &str, options: CompileOptions) -> Result<Program, CompileError> {
    compile(source, options, &[], Default::default(), &mut |_| false)
}

/// Compile JavaScript code units, retaining unpaired surrogates in literals and spans.
pub fn compile_script_utf16(
    units: &[u16],
    options: CompileOptions,
) -> Result<Program, CompileError> {
    from_units(units, options, Default::default(), &mut |_| false)
}
fn from_units(
    units: &[u16],
    options: CompileOptions,
    ctx: EvalContext,
    private: &mut impl FnMut(&str) -> bool,
) -> Result<Program, CompileError> {
    if let Ok(source) = String::from_utf16(units) {
        return compile(&source, options, &[], ctx, private);
    }
    use std::fmt::Write;
    let mut source = String::new();
    let mut escapes = vec![];
    for unit in char::decode_utf16(units.iter().copied()) {
        match unit {
            Ok(c) => source.push(c),
            Err(err) => {
                escapes.push(source.len());
                // Reuse a trailing odd backslash so the lexer still cooks one unit.
                if source.bytes().rev().take_while(|&c| c == b'\\').count() % 2 == 0 {
                    source.push('\\');
                }
                write!(source, "u{:04x}", err.unpaired_surrogate()).unwrap();
            }
        }
    }
    compile(&source, options, &escapes, ctx, private)
}

fn compile(
    source: &str,
    options: CompileOptions,
    escapes: &[usize],
    _ctx: EvalContext,
    _private: &mut impl FnMut(&str) -> bool,
) -> Result<Program, CompileError> {
    let arena = oxc_allocator::Allocator::default();
    let goal = if options.module_body {
        #[cfg(not(feature = "modules"))]
        return Err(CompileError::Unsupported {
            offset: 0,
            construct: "modules disabled",
        });
        #[cfg(feature = "modules")]
        oxc_span::SourceType::mjs()
    } else {
        oxc_span::SourceType::script()
    };
    let parse = |text| {
        oxc_parser::Parser::new(&arena, text, goal)
            .with_options(oxc_parser::ParseOptions {
                parse_regular_expression: true,
                ..Default::default()
            })
            .parse()
    };
    let mut parsed = parse(source);
    #[cfg(not(feature = "annexb"))]
    let call_targets = [];
    #[cfg(feature = "annexb")]
    let (source, positions, call_targets) = {
        let mut call_targets = Vec::<usize>::new();
        let mut text = source;
        let mut positions = escapes.to_vec();
        // Oxc's SimpleAssignmentTarget cannot hold a call. Retain the entire call subtree
        // with a temporary member suffix in the parser view. Codegen checks its parent,
        // strictness and callee before emitting the runtime ReferenceError.
        while !options.module_body && !options.with_strict && parsed.fatal_error {
            let Some(error) = parsed
                .diagnostics
                .iter()
                .find(|e| e.message == "Cannot assign to this expression")
            else {
                break;
            };
            let Some(label) = error.labels.iter().next() else {
                break;
            };
            let end = (label.offset() + label.len()) as usize;
            if !text.get(..end).is_some_and(|s| s.ends_with(')')) || call_targets.contains(&end) {
                break;
            }
            let mut adjusted = String::from(text);
            adjusted.insert_str(end, ".x");
            for p in positions.iter_mut().chain(call_targets.iter_mut()) {
                if *p >= end {
                    *p += 2;
                }
            }
            call_targets.push(end);
            text = arena.alloc_str(&adjusted);
            parsed = parse(text);
        }
        (text, positions, call_targets)
    };
    #[cfg(feature = "annexb")]
    let escapes = positions.as_slice();
    #[cfg(not(feature = "annexb"))]
    if let Some(comment) = parsed.program.comments.iter().find(|c| {
        let text = &source[c.span.start as usize..c.span.end as usize];
        text.starts_with("<!--") || text.starts_with("-->")
    }) {
        return Err(CompileError::Unsupported {
            offset: comment.span.start,
            construct: "Annex B comments disabled",
        });
    }
    if options.with_strict && !options.module_body {
        // The caller can impose strict mode on a Script. Keep the Script goal
        // so identifier "await" and top-level resource checks stay correct.
        let builder = oxc_ast::builder::AstBuilder::from_program(&arena, &parsed.program);
        parsed
            .program
            .directives
            .push(oxc_ast::ast::Directive::new_use_strict(&builder));
    }
    let checked = oxc_semantic::SemanticBuilder::new()
        .with_check_syntax_error(true)
        .with_build_nodes(true)
        .build(&parsed.program);
    let syntax = |offset, message| syntax_error(source, escapes, &call_targets, offset, message);
    let mut diagnostics = parsed
        .diagnostics
        .iter()
        .chain(checked.diagnostics.iter())
        .map(|error| {
            let offset = error
                .labels
                .iter()
                .next()
                .map_or(0, |label| label.offset() as usize);
            (offset, &error.message)
        });
    #[cfg(feature = "eval-context")]
    let first = diagnostics.find(|(offset, message)| {
        !_ctx.allows(message, *offset, checked.semantic.nodes(), _private)
    });
    #[cfg(not(feature = "eval-context"))]
    let first = diagnostics.next();
    if let Some((offset, diagnostic)) = first {
        let message = if diagnostic.starts_with("Private identifier '#")
            || diagnostic.starts_with("Private field '#")
        {
            format!(
                "Undeclared private name '{}'",
                diagnostic.split('\'').nth(1).unwrap_or("")
            )
        } else if diagnostic.starts_with("`await` is only allowed") {
            "await is only valid in async functions and modules".into()
        } else {
            diagnostic.to_string()
        };
        return Err(syntax(offset, message));
    }
    #[cfg(feature = "eval-context")]
    if let Some(at) = _ctx.check_arguments(checked.semantic.nodes()) {
        return Err(syntax(
            at,
            "arguments is not allowed in a class initializer".into(),
        ));
    }
    codegen::script(
        checked.semantic.nodes(),
        source,
        options,
        escapes,
        &call_targets,
    )
}

fn syntax_error(
    source: &str,
    escapes: &[usize],
    call_targets: &[usize],
    offset: usize,
    message: String,
) -> CompileError {
    let at = source.floor_char_boundary(offset.min(source.len()));
    let prefix = &source[..at];
    let mut line = 1;
    let mut start = 0;
    let mut cr = false;
    for (i, c) in prefix.char_indices() {
        if matches!(c, '\r' | '\n' | '\u{2028}' | '\u{2029}') {
            if !cr || c != '\n' {
                line += 1;
            }
            start = i + c.len_utf8();
        }
        cr = c == '\r';
    }
    let map = offsets::Offsets::new(source, escapes, call_targets);
    CompileError::Syntax {
        message,
        line,
        column: 1 + map.get(at as u32) - map.get(start as u32),
    }
}
