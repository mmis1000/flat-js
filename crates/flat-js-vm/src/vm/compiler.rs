//! Optional in-process compilation for a pending eval or dynamic function.
use super::{StepResult, Vm, VmError};
use flat_js_compiler::{
    eval::{compile_with_resolver, EvalContext},
    CompileError, CompileOptions,
};

impl Vm {
    /// Complete a request in the VM's current realm. Yield after entering the
    /// program so the host keeps the same fuel and scheduling boundaries.
    pub fn compile_pending(&mut self, max_units: usize) -> StepResult {
        let Some(bytes) = self.pending_compile_source() else {
            return StepResult::Error(VmError::InvalidProgram);
        };
        if bytes.len() > max_units.saturating_mul(3) {
            return self.compile_fail("Source exceeds the compilation limit");
        }
        let units = crate::bridge::decode_source(bytes);
        if units.len() > max_units {
            return self.compile_fail("Source exceeds the compilation limit");
        }
        let ctx = EvalContext {
            flags: self.pending_compile_flags(),
            body_start: self.pending_body_start() as usize,
            ..Default::default()
        };
        let options = CompileOptions {
            eval_mode: true,
            range: true,
            ..Default::default()
        };
        let program = match compile_with_resolver(&units, ctx, options, |name| {
            self.has_private_name(self.scope, name)
        }) {
            Ok(p) => p,
            Err(CompileError::Syntax { message, .. }) => return self.compile_fail(&message),
            Err(CompileError::Unsupported { .. }) => {
                return StepResult::Error(VmError::InvalidProgram)
            }
        };
        let pending = self.pending_compile.as_mut().unwrap();
        let count = program.words.len();
        pending.staging_code = program.words;
        for index in program.negative_zeros {
            pending.staging_neg_zero.resize(index as usize, false);
            pending.staging_neg_zero.push(true);
        }
        if let Err(error) = self.compile_finish(count) {
            return StepResult::Error(error);
        }
        let spans = program
            .spans
            .chunks_exact(3)
            .map(|s| (s[0] as usize, s[1], s[2]))
            .collect();
        self.set_program_source(self.prog_id, units, spans);
        let mut last = None;
        let mut lines = vec![];
        for (i, [row, col, _, _]) in program.source_map.into_iter().enumerate() {
            if last != Some((row, col)) {
                lines.push((i as u32, row + 1, col + 1));
                last = Some((row, col));
            }
        }
        self.set_program_lines(self.prog_id, "eval".into(), lines);
        StepResult::Yielded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evaluate(source: &str, limit: usize) -> f64 {
        let program = flat_js_compiler::compile_script(
            source,
            CompileOptions {
                eval_mode: true,
                ..Default::default()
            },
        )
        .unwrap();
        let mut vm = Vm::new();
        vm.code = program.words;
        vm.prepare(vm.code.len()).unwrap();
        for _ in 0..100 {
            let mut result = vm.step(100_000);
            if let StepResult::CompileRequest = result {
                result = vm.compile_pending(limit);
            }
            match result {
                StepResult::Yielded => continue,
                StepResult::Done(value) => return value.to_f64(),
                other => panic!("unexpected result for {source}: {other:?}"),
            }
        }
        panic!("did not finish {source}")
    }

    #[test]
    fn runtime_compilation_uses_the_callers_scope() {
        assert_eq!(
            evaluate(
                "class C{#x=40; f(y){return eval('this.#x+y')}} new C().f(2)",
                1000
            ),
            42.0
        );
        assert_eq!(evaluate("new Function('x','return x*2')(21)", 1000), 42.0);
        assert_eq!(evaluate("1/eval('-0')", 1000), f64::NEG_INFINITY);
    }

    #[test]
    fn rejects_invalid_and_oversized_sources_in_the_guest() {
        assert_eq!(
            evaluate(
                "try{eval('(')}catch(e){e instanceof SyntaxError ? 1 : 0}",
                1000
            ),
            1.0
        );
        assert_eq!(
            evaluate(
                "try{eval('222')}catch(e){e instanceof SyntaxError ? 1 : 0}",
                2
            ),
            1.0
        );
        assert_eq!(evaluate("eval('42')", 2), 42.0);
    }
}
