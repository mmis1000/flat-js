use flat_js_compiler::{compile_script, wire};
use std::io::{self, Write};
fn main() -> io::Result<()> {
    let flags = std::env::args().skip(1).fold(0, |flags, arg| {
        flags
            | match arg.as_str() {
                "--module" => 32,
                "--eval-mode" => 1,
                "--strict" => 2,
                "--preserve-names" => 4,
                "--range" => 8,
                _ => {
                    eprintln!("Unknown option {arg}");
                    std::process::exit(2)
                }
            }
    });
    let source = io::read_to_string(io::stdin())?;
    let options = wire::options(flags);
    #[cfg(feature = "modules")]
    let result = if options.module_body {
        flat_js_compiler::compile_module(&source, options)
    } else {
        compile_script(&source, options)
    };
    #[cfg(not(feature = "modules"))]
    let result = compile_script(&source, options);
    let failed = result.is_err();
    let words = wire::pack(result);
    let mut out = io::BufWriter::new(io::stdout().lock());
    for word in words {
        out.write_all(&word.to_le_bytes())?;
    }
    out.flush()?;
    if failed {
        std::process::exit(1);
    }
    Ok(())
}
