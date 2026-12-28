//! Native runner for the trusted benchmark bytecode from scripts/bench-rust-v8.cjs.

use flat_js_vm::{
    bytecode::PROGRAM_EXTRA,
    limits,
    value::JsValue,
    vm::{StepResult, Vm, HOST_ID_TIME},
};
use std::io::{self, Read};
use std::time::{SystemTime, UNIX_EPOCH};

fn main() -> Result<(), String> {
    let mut input = Vec::new();
    io::stdin()
        .read_to_end(&mut input)
        .map_err(|e| e.to_string())?;
    if input.is_empty() || input.len() % 8 != 0 {
        return Err("Expected compiled program words on stdin".into());
    }
    let words = input
        .chunks_exact(8)
        .map(|b| f64::from_le_bytes(b.try_into().unwrap()));
    let mut vm = Vm::new();
    vm.put_words(PROGRAM_EXTRA, words);
    vm.prepare_extra(input.len() / 8)
        .map_err(|e| format!("Loading benchmark failed: {e:?}"))?;
    drop(input);

    loop {
        limits::start_slice();
        match vm.step(1_000_000) {
            StepResult::Done(value) => {
                println!("{}", vm.format_value(value));
                return Ok(());
            }
            StepResult::Yielded => {}
            StepResult::HostCall(HOST_ID_TIME) => {
                let elapsed = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|e| e.to_string())?;
                vm.resume_host_return(JsValue::from_number(elapsed.as_millis() as f64))
                    .map_err(|e| format!("Could not return the clock reading: {e:?}"))?;
            }
            StepResult::Thrown(error) => return Err(vm.format_value(error)),
            other => return Err(format!("Unexpected VM stop: {other:?}")),
        }
    }
}
