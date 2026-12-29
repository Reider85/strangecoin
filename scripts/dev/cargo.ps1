# Windows host cargo wrapper.
# Sets the mandatory toolchain environment (msys64 as/dlltool + CARGO_HOME junction)
# in the same process and forwards all arguments to cargo.
# Usage: .\scripts\dev\cargo.ps1 <cargo args...>
# Example: .\scripts\dev\cargo.ps1 test -p strangecoin-core --lib
$env:PATH = "C:\msys64\mingw64\bin;$env:PATH"
$env:CARGO_HOME = "C:\rt\cargo_home"
& cargo @args
exit $LASTEXITCODE
