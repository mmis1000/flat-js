//! Independent size and acceptance probe. Each build selects one parser.
use std::cell::RefCell;
thread_local! { static SOURCE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) }; }

#[no_mangle]
pub extern "C" fn input(len: usize) -> *mut u8 {
    SOURCE.with_borrow_mut(|buf| {
        buf.resize(len, 0);
        buf.as_mut_ptr()
    })
}

#[no_mangle]
pub extern "C" fn parse(module: bool) -> bool {
    SOURCE.with_borrow(|buf| std::str::from_utf8(buf).is_ok_and(|text| accepts(text, module)))
}

#[cfg(feature = "oxc")]
fn accepts(text: &str, module: bool) -> bool {
    use oxc_span::SourceType;
    let arena = oxc_allocator::Allocator::default();
    let goal = if module {
        SourceType::mjs()
    } else {
        SourceType::script()
    };
    let parsed = oxc_parser::Parser::new(&arena, text, goal).parse();
    if parsed.fatal_error || !parsed.diagnostics.is_empty() {
        return false;
    }
    #[cfg(feature = "semantic")]
    return oxc_semantic::SemanticBuilder::new()
        .with_check_syntax_error(true)
        .build(&parsed.program)
        .diagnostics
        .is_empty();
    #[cfg(not(feature = "semantic"))]
    true
}

#[cfg(all(feature = "boa", not(feature = "oxc")))]
fn accepts(text: &str, module: bool) -> bool {
    use boa_parser::{Parser, Source};
    let mut parser = Parser::new(Source::from_bytes(text));
    let scope = boa_ast::scope::Scope::new_global();
    let mut interner = boa_interner::Interner::default();
    if module {
        parser.parse_module(&scope, &mut interner).is_ok()
    } else {
        parser.parse_script(&scope, &mut interner).is_ok()
    }
}

#[cfg(not(any(feature = "oxc", feature = "boa")))]
fn accepts(text: &str, _: bool) -> bool {
    !text.is_empty()
}
