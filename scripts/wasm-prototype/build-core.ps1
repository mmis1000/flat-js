$ErrorActionPreference = 'Stop'
$work = [IO.Path]::GetFullPath("$PSScriptRoot/../../lib/wasm-lab")
Push-Location $work
try {
    $java = (Get-Item 'jdk-27*/bin/java.exe' -ErrorAction SilentlyContinue | Select-Object -First 1).FullName
    if (-not $java) { $java = 'java' }

    $opt = @('--all-features', '--disable-custom-descriptors', '-O3')

    Write-Host "Building core-wat.wasm..."
    node node_modules/binaryen/bin/wasm-opt "$PSScriptRoot/core.wat" @opt -o core-wat.wasm
    if ($LASTEXITCODE -ne 0) { throw "wasm-opt failed for core.wat" }

    Write-Host "Building core-rust-linear.wasm..."
    $rustCrate = [IO.Path]::GetFullPath("$PSScriptRoot/../../crates/flat-js-vm")
    cargo build --release --target wasm32-unknown-unknown --manifest-path "$rustCrate/Cargo.toml"
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed for flat-js-vm" }
    node node_modules/binaryen/bin/wasm-opt "$rustCrate/target/wasm32-unknown-unknown/release/flat_js_vm.wasm" @opt -o core-rust-linear.wasm
    if ($LASTEXITCODE -ne 0) { throw "wasm-opt failed for core-rust-linear.wasm" }

    foreach ($variant in @('core-kt-tagged', 'core-kt-boxed')) {
        Write-Host "Building $variant.wasm..."
        $source = Get-Content "$PSScriptRoot/Core.kt" -Raw
        if ($variant -eq 'core-kt-boxed') {
            $source = $source.Replace('const val BOXED = false', 'const val BOXED = true')
        }
        Set-Content CoreBuild.kt $source
        $compiler = @(
            '-cp', 'kotlinc/lib/*',
            'org.jetbrains.kotlin.cli.js.KotlinWasmCompiler',
            '-Xwasm-target=wasm-wasi',
            '-Xwasm-use-traps-instead-of-exceptions',
            '-libraries', "$work/stdlib.klib",
            '-ir-output-name', 'corevm'
        )
        & $java @compiler -ir-output-dir "$work/klib" '-opt-in=kotlin.wasm.ExperimentalWasmInterop' CoreBuild.kt
        if ($LASTEXITCODE -ne 0) { throw "kotlinc klib failed for $variant" }
        & $java @compiler -ir-output-dir "$work/out-core" -Xir-produce-js -Xir-dce "-Xinclude=$work/klib/corevm.klib" -main noCall
        if ($LASTEXITCODE -ne 0) { throw "kotlinc wasm failed for $variant" }
        node node_modules/binaryen/bin/wasm-opt out-core/corevm.wasm @opt -o "$variant.wasm"
        if ($LASTEXITCODE -ne 0) { throw "wasm-opt failed for $variant" }
    }
    Write-Host "Build succeeded!"
} finally {
    Pop-Location
}
