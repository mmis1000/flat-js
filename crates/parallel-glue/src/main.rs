//! Replace the memory intrinsics after LTO. All function and private memory indices stay stable.
use std::{collections::HashMap, env, fs};
use wasm_encoder::{
    CodeSection, CustomSection, EntityType, Function, ImportSection, Instruction::*, MemArg, MemoryType, Module, RawSection,
};
use wasmparser::{
    Parser,
    Payload::*,
    ValType::{I32, I64},
    Validator,
};

fn intrinsic(name: &str, ty: &wasmparser::FuncType) -> Function {
    let mut f = Function::new([]);
    let m = |align| MemArg {
        offset: 0,
        align,
        target: wasm_encoder::MemArgTarget::Memory(1),
        ordering: None,
    };
    let (params, results, ops) = match name {
        "m1_size" => (vec![], vec![I32], vec![MemorySize(1), I32Const(16), I32Shl]),
        "m1_park" => (
            vec![I32],
            vec![],
            vec![LocalGet(0), I32Const(1), I64Const(-1), MemoryAtomicWait32(m(2)), Drop],
        ),
        "m1_wake" => (
            vec![I32],
            vec![],
            vec![LocalGet(0), I32Const(i32::MAX), MemoryAtomicNotify(m(2)), Drop],
        ),
        "m1_load1" => (vec![I32], vec![I64], vec![LocalGet(0), I64AtomicLoad8U(m(0))]),
        "m1_store1" => (vec![I32, I64], vec![], vec![LocalGet(0), LocalGet(1), I64AtomicStore8(m(0))]),
        "m1_cas1" => (
            vec![I32, I64, I64],
            vec![I64],
            vec![LocalGet(0), LocalGet(1), LocalGet(2), I64AtomicRmw8CmpxchgU(m(0))],
        ),
        "m1_load2" => (vec![I32], vec![I64], vec![LocalGet(0), I64AtomicLoad16U(m(1))]),
        "m1_store2" => (vec![I32, I64], vec![], vec![LocalGet(0), LocalGet(1), I64AtomicStore16(m(1))]),
        "m1_cas2" => (
            vec![I32, I64, I64],
            vec![I64],
            vec![LocalGet(0), LocalGet(1), LocalGet(2), I64AtomicRmw16CmpxchgU(m(1))],
        ),
        "m1_load4" => (vec![I32], vec![I64], vec![LocalGet(0), I64AtomicLoad32U(m(2))]),
        "m1_store4" => (vec![I32, I64], vec![], vec![LocalGet(0), LocalGet(1), I64AtomicStore32(m(2))]),
        "m1_cas4" => (
            vec![I32, I64, I64],
            vec![I64],
            vec![LocalGet(0), LocalGet(1), LocalGet(2), I64AtomicRmw32CmpxchgU(m(2))],
        ),
        "m1_load8" => (vec![I32], vec![I64], vec![LocalGet(0), I64AtomicLoad(m(3))]),
        "m1_store8" => (vec![I32, I64], vec![], vec![LocalGet(0), LocalGet(1), I64AtomicStore(m(3))]),
        "m1_cas8" => (
            vec![I32, I64, I64],
            vec![I64],
            vec![LocalGet(0), LocalGet(1), LocalGet(2), I64AtomicRmwCmpxchg(m(3))],
        ),
        _ => {
            let op = match name {
                "m1_add1" => I64AtomicRmw8AddU(m(0)),
                "m1_add2" => I64AtomicRmw16AddU(m(1)),
                "m1_add4" => I64AtomicRmw32AddU(m(2)),
                "m1_add8" => I64AtomicRmwAdd(m(3)),
                "m1_sub1" => I64AtomicRmw8SubU(m(0)),
                "m1_sub2" => I64AtomicRmw16SubU(m(1)),
                "m1_sub4" => I64AtomicRmw32SubU(m(2)),
                "m1_sub8" => I64AtomicRmwSub(m(3)),
                "m1_and1" => I64AtomicRmw8AndU(m(0)),
                "m1_and2" => I64AtomicRmw16AndU(m(1)),
                "m1_and4" => I64AtomicRmw32AndU(m(2)),
                "m1_and8" => I64AtomicRmwAnd(m(3)),
                "m1_or1" => I64AtomicRmw8OrU(m(0)),
                "m1_or2" => I64AtomicRmw16OrU(m(1)),
                "m1_or4" => I64AtomicRmw32OrU(m(2)),
                "m1_or8" => I64AtomicRmwOr(m(3)),
                "m1_xor1" => I64AtomicRmw8XorU(m(0)),
                "m1_xor2" => I64AtomicRmw16XorU(m(1)),
                "m1_xor4" => I64AtomicRmw32XorU(m(2)),
                "m1_xor8" => I64AtomicRmwXor(m(3)),
                "m1_exchange1" => I64AtomicRmw8XchgU(m(0)),
                "m1_exchange2" => I64AtomicRmw16XchgU(m(1)),
                "m1_exchange4" => I64AtomicRmw32XchgU(m(2)),
                "m1_exchange8" => I64AtomicRmwXchg(m(3)),
                _ => panic!("unknown memory intrinsic {name}"),
            };
            (vec![I32, I64], vec![I64], vec![LocalGet(0), LocalGet(1), op])
        }
    };
    assert_eq!(ty.params(), params, "{name}");
    assert_eq!(ty.results(), results, "{name}");
    for op in ops {
        f.instruction(&op);
    }
    f.instruction(&wasm_encoder::Instruction::End);
    f
}
fn main() {
    let args: Vec<_> = env::args_os().collect();
    let bytes = fs::read(&args[1]).unwrap();
    let mut types = vec![];
    let mut functions = vec![];
    let mut names = HashMap::new();
    let mut memory = None;
    for part in Parser::new(0).parse_all(&bytes) {
        match part.unwrap() {
            TypeSection(r) => types = r.into_iter_err_on_gc_types().collect::<Result<_, _>>().unwrap(),
            FunctionSection(r) => functions = r.into_iter().collect::<Result<_, _>>().unwrap(),
            ImportSection(_) => panic!("expected standalone Rust module"),
            MemorySection(r) => {
                assert_eq!(r.count(), 1);
                memory = Some(r.into_iter().next().unwrap().unwrap());
            }
            ExportSection(r) => {
                for e in r {
                    let e = e.unwrap();
                    if e.name.starts_with("m1_") {
                        assert_eq!(e.kind, wasmparser::ExternalKind::Func);
                        assert!(names.insert(e.index, e.name).is_none());
                    }
                }
            }
            _ => {}
        }
    }
    assert_eq!(names.len(), 15 + 6 * 4);
    let mem = memory.unwrap();
    assert!(!mem.memory64 && !mem.shared && mem.page_size_log2.is_none() && mem.maximum.is_none());
    let private = MemoryType {
        minimum: mem.initial,
        maximum: None,
        memory64: false,
        shared: false,
        page_size_log2: None,
    };
    let mut imports = ImportSection::new();
    imports.import("env", "memory", EntityType::Memory(private));
    imports.import(
        "env",
        "shared",
        EntityType::Memory(MemoryType {
            minimum: 3,
            maximum: Some(65535),
            shared: true,
            ..private
        }),
    );
    let mut module = Module::new();
    let mut code = CodeSection::new();
    let mut index = 0;
    for part in Parser::new(0).parse_all(&bytes) {
        let part = part.unwrap();
        match part {
            MemorySection(_) | CodeSectionStart { .. } => continue,
            CodeSectionEntry(body) => {
                if let Some(name) = names.remove(&index) {
                    code.function(&intrinsic(name, &types[functions[index as usize] as usize]));
                } else {
                    code.raw(&bytes[body.range().start as usize..body.range().end as usize]);
                }
                index += 1;
                if index as usize == functions.len() {
                    module.section(&code);
                }
            }
            _ => {
                if let Some((id, range)) = part.as_section() {
                    module.section(&RawSection {
                        id,
                        data: &bytes[range.start as usize..range.end as usize],
                    });
                    if id == 1 {
                        module.section(&imports);
                    }
                }
            }
        }
    }
    assert!(names.is_empty());
    module.section(&CustomSection {
        name: "flat-js-pages".into(),
        data: (mem.initial as u32).to_le_bytes().to_vec().into(),
    });
    let out = module.finish();
    Validator::new().validate_all(&out).unwrap();
    fs::write(&args[2], out).unwrap();
}
