//! Word-aligned wire format shared by the command-line and WebAssembly hosts.
use crate::{CompileError, CompileOptions, Program};

#[cfg(any(feature = "modules", feature = "function-table"))]
fn units(buffer: &mut Vec<u32>, value: &[u16]) {
    buffer.push(value.len() as u32);
    buffer.extend(value.iter().copied().map(u32::from));
}
fn text(buffer: &mut Vec<u32>, value: &str) {
    let start = buffer.len();
    buffer.push(0);
    buffer.extend(value.encode_utf16().map(u32::from));
    buffer[start] = (buffer.len() - start - 1) as u32;
}

pub fn pack(result: Result<Program, CompileError>) -> Vec<u32> {
    let mut buf = vec![1];
    match result {
        Ok(p) => {
            buf.extend([
                0,
                p.code_length,
                p.words.len() as u32,
                p.negative_zeros.len() as u32,
                p.spans.len() as u32,
            ]);
            buf.extend(p.words.into_iter().map(|w| w as u32));
            buf.extend(p.negative_zeros);
            buf.extend(p.spans);
            #[cfg(feature = "debug-info")]
            {
                buf.push(p.source_map.len() as u32);
                buf.extend(p.source_map.into_iter().flatten());
                buf.extend(p.internals.into_iter().map(u32::from));
                buf.push(p.scope_debug_map.len() as u32);
                for (pc, names) in p.scope_debug_map {
                    buf.extend([pc, names.len() as u32]);
                    for name in names {
                        text(&mut buf, &name);
                    }
                }
            }
            #[cfg(not(feature = "debug-info"))]
            buf.extend([0, 0]);
            #[cfg(feature = "function-table")]
            if let Some(functions) = &p.functions {
                units(&mut buf, functions);
            } else {
                buf.push(0);
            }
            #[cfg(not(feature = "function-table"))]
            buf.push(0);
            #[cfg(feature = "modules")]
            if let Some(m) = p.module {
                buf.extend([
                    1,
                    m.body_offset,
                    u32::from(m.has_await),
                    m.requests.len() as u32,
                ]);
                for r in m.requests {
                    units(&mut buf, &r.specifier);
                    text(&mut buf, r.phase);
                    buf.push(r.attributes.len() as u32);
                    for (key, val) in r.attributes {
                        units(&mut buf, &key);
                        units(&mut buf, &val);
                    }
                }
                for list in [m.imports, m.exports] {
                    buf.push(list.len() as u32);
                    for (local, link) in list {
                        text(&mut buf, &local);
                        buf.push(link.request.map_or(0, |i| i + 1));
                        buf.push(u32::from(link.name.is_some()));
                        if let Some(n) = link.name {
                            text(&mut buf, &n);
                        }
                    }
                }
                buf.push(m.stars.len() as u32);
                buf.extend(m.stars);
                return buf;
            }
            buf.push(0);
        }
        Err(CompileError::Syntax {
            message,
            line,
            column,
        }) => {
            buf.extend([1, line, column]);
            text(&mut buf, &message);
        }
        Err(CompileError::Unsupported { offset, construct }) => {
            buf.extend([2, offset, 0]);
            text(&mut buf, construct);
        }
    }
    buf
}

pub fn options(flags: u32) -> CompileOptions {
    CompileOptions {
        runtime_eval: flags & 16 != 0,
        eval_mode: flags & 1 != 0,
        dynamic_function: false,
        module_body: flags & 32 != 0,
        with_strict: flags & 34 != 0,
        preserve_runtime_binding_names: flags & 36 != 0,
        #[cfg(feature = "debug-info")]
        range: flags & 8 != 0,
        #[cfg(feature = "debug-info")]
        debug: flags & 64 != 0,
    }
}

#[cfg(feature = "wasm")]
mod wasm {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static INPUT: RefCell<Vec<u16>> = const {RefCell::new(Vec::new())};
        static OUTPUT: RefCell<Vec<u32>> = const {RefCell::new(Vec::new())};
    }

    #[no_mangle]
    pub extern "C" fn compiler_input(len: usize) -> *mut u16 {
        // Older hosts only signal that they have finished reading by starting the next request.
        compiler_release_output();
        INPUT.with_borrow_mut(|v| {
            v.resize(len, 0);
            v.as_mut_ptr()
        })
    }

    fn compile(run: impl FnOnce(&[u16]) -> Result<Program, CompileError>) -> usize {
        // Release the input before allocating the wire result, including on syntax errors.
        let result = run(&INPUT.take());
        let output = pack(result);
        let len = output.len();
        OUTPUT.set(output);
        len
    }

    #[no_mangle]
    pub extern "C" fn compiler_compile_script(flags: u32) -> usize {
        compile(|units| crate::compile_script_utf16(units, options(flags)))
    }

    #[cfg(feature = "modules")]
    #[no_mangle]
    pub extern "C" fn compiler_compile_module(flags: u32) -> usize {
        compiler_compile_script((flags | 32) & !1)
    }

    #[cfg(feature = "eval-context")]
    #[no_mangle]
    pub extern "C" fn compiler_compile_eval(
        len: usize,
        flags: u32,
        eval_flags: u32,
        body_start: usize,
    ) -> usize {
        compile(|units| {
            let Some((src, private)) = units.split_at_checked(len) else {
                return Err(CompileError::Unsupported {
                    offset: 0,
                    construct: "eval length",
                });
            };
            let names: Vec<_> = private
                .split(|&c| c == 0)
                .filter(|s| !s.is_empty())
                .map(String::from_utf16_lossy)
                .collect();
            crate::eval::compile_eval(
                src,
                crate::eval::EvalContext {
                    flags: eval_flags,
                    private_names: &names,
                    body_start,
                },
                options(flags),
            )
        })
    }

    #[no_mangle]
    pub extern "C" fn compiler_output() -> *const u32 {
        OUTPUT.with_borrow(|v| v.as_ptr())
    }

    #[no_mangle]
    pub extern "C" fn compiler_release_output() {
        OUTPUT.set(Vec::new());
    }

    #[test]
    fn wire_buffers_follow_the_request_lifetime() {
        compiler_input(128);
        INPUT.with_borrow_mut(|v| v.fill(b' ' as u16));
        let len = compiler_compile_script(0);
        assert_eq!(INPUT.with_borrow(Vec::capacity), 0);
        OUTPUT.with_borrow(|v| {
            assert_eq!(v.len(), len);
            assert_eq!(&v[..2], &[1, 0]);
        });

        // A host can start its next request without explicitly releasing the previous one.
        compiler_input(1);
        assert_eq!(OUTPUT.with_borrow(Vec::capacity), 0);
        INPUT.with_borrow_mut(|v| v[0] = b'(' as u16);
        compiler_compile_script(0);
        assert_eq!(INPUT.with_borrow(Vec::capacity), 0);
        assert_eq!(OUTPUT.with_borrow(|v| v[1]), 1);
        compiler_release_output();
        assert_eq!(OUTPUT.with_borrow(Vec::capacity), 0);
    }

    #[cfg(all(test, feature = "eval-context"))]
    #[test]
    fn invalid_eval_length_consumes_the_input() {
        compiler_input(1);
        compiler_compile_eval(2, 0, 0, 0);
        assert_eq!(INPUT.with_borrow(Vec::capacity), 0);
        assert_eq!(OUTPUT.with_borrow(|v| v[1]), 2);
        compiler_release_output();
    }
}
