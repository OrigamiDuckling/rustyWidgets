$ErrorActionPreference='Stop'
Push-Location (Join-Path $PSScriptRoot '..')
$original=$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS
try {
 $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS='-C target-feature=+crt-static'
 cargo build --locked --target x86_64-pc-windows-msvc --release
 if ($LASTEXITCODE -ne 0) {throw "Release failed"}
 New-Item -ItemType Directory -Force -Path dist | Out-Null
 Copy-Item -LiteralPath 'target\x86_64-pc-windows-msvc\release\rustyWidgets.exe' -Destination 'dist\rustyWidgets.exe'
} finally {
 $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS=$original
 Pop-Location
}
