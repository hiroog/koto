# Builds koto and the Rust reference programs, runs each benchmark $Runs times and
# prints the best hot-loop time (ms, measured inside each program with a clock).
# Every pair must print the same checksum; "same result" checks that.
# All runs are pinned to one logical CPU ($Affinity, hex mask). On a hybrid Intel CPU
# (e.g. i7-13700) leaving it to the scheduler mixes P-core and E-core runs, which
# differ by up to 3x for SIMD code. Mask 4 = logical CPU 2 = a P-core on the i7-13700.
param([int]$Runs = 5, [string]$Affinity = "4")
$ErrorActionPreference = "Continue"
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
cargo build --release -q
New-Item -ItemType Directory -Force bench\rust\out | Out-Null

function Invoke-Pinned($exe, $argv) {
    $cmd = "start `"`" /b /wait /affinity $Affinity `"$exe`" " + ($argv -join " ")
    cmd /c $cmd 2>&1
}

function Get-Best($exe, $argv) {
    $best = [double]::MaxValue; $check = ""
    for ($r = 0; $r -lt $Runs; $r++) {
        $out = Invoke-Pinned $exe $argv
        $check = $out[0]; $ms = [double]$out[1]
        if ($ms -lt $best) { $best = $ms }
    }
    return @($check, $best)
}

# koto build time = lex + parse + typecheck + Cranelift codegen + JIT link (from --time)
function Get-KotoBuild($exe, $file) {
    $best = [double]::MaxValue
    for ($r = 0; $r -lt $Runs; $r++) {
        $line = (Invoke-Pinned $exe @($file, "--time") | Where-Object { "$_" -like "*build total*" }) -as [string]
        $v = [double]([regex]::Match($line, "build total ([\d.]+) ms").Groups[1].Value)
        if ($v -lt $best) { $best = $v }
    }
    return $best
}

foreach ($r in "vec_math", "particles_soa", "particles_soa_iter", "particles_aos", "nbody", "vec3_batch", "vec3_batch_simd") {
    rustc -O "bench\rust\$r.rs" -o "bench\rust\out\$r.exe"
}

# koto example, rust exe, rust args, label of the rust variant
$cases = @(
    @("vec_math", "vec_math", @(), "inlined scalar"),
    @("vec_math_inline", "vec_math", @(), "inlined scalar"),
    @("vec_math_simd", "vec_math", @(), "inlined scalar"),
    @("particles_soa", "particles_soa", @(), "indexed (bounds checks)"),
    @("particles_aos", "particles_aos", @(), "indexed (bounds checks)"),
    @("particles_simd4", "particles_soa_iter", @(), "iterators, auto-vectorized SSE"),
    @("particles_simd8", "particles_soa_iter", @(), "iterators, auto-vectorized SSE"),
    @("nbody", "nbody", @(), "scalar"),
    @("vec3_batch", "vec3_batch", @(), "scalar (LLVM did not vectorize)"),
    @("vec3_batch_inline", "vec3_batch", @(), "scalar (LLVM did not vectorize)"),
    @("vec3_batch_simd", "vec3_batch_simd", @("sse"), "std::arch SSE intrinsics"),
    @("vec3_batch_simd_inline", "vec3_batch_simd", @("sse"), "std::arch SSE intrinsics"),
    @("vec3_batch_simd_inl", "vec3_batch_simd", @("sse"), "std::arch SSE intrinsics"),
    @("vec3_batch_simd_inl", "vec3_batch_simd", @("avx"), "std::arch AVX intrinsics")
)
$rows = @()
foreach ($c in $cases) {
    $file = "examples\$($c[0]).k"
    $k = Get-Best ".\target\release\koto.exe" @($file)
    $rs = Get-Best "bench\rust\out\$($c[1]).exe" $c[2]
    $rows += [pscustomobject]@{
        koto = $c[0]
        "build ms" = [math]::Round((Get-KotoBuild ".\target\release\koto.exe" $file), 2)
        "koto ms" = [math]::Round($k[1], 1)
        "rust ms" = [math]::Round($rs[1], 1)
        "koto/rust" = [math]::Round($k[1] / $rs[1], 2)
        "rust variant" = $c[3]
        "same result" = ($k[0] -eq $rs[0])
    }
}
$rows | Format-Table -AutoSize | Out-String -Width 200

# AOT: the same programs as Windows executables (koto build), against the JIT
function Get-ExeBuild($file, $exe) {
    $best = [double]::MaxValue
    for ($r = 0; $r -lt $Runs; $r++) {
        $line = (& .\target\release\koto.exe build $file -o $exe --time 2>&1 | Where-Object { "$_" -like "*total*" }) -as [string]
        $v = [double]([regex]::Match($line, "total ([\d.]+) ms").Groups[1].Value)
        if ($v -lt $best) { $best = $v }
    }
    return $best
}
New-Item -ItemType Directory -Force build | Out-Null
$aot = foreach ($n in "vec_math", "vec_math_inline", "particles_soa", "particles_simd8", "nbody", "vec3_batch_simd", "vec3_batch_simd_inline") {
    $file = "examples\$n.k"; $exe = "build\$n.exe"
    $eb = Get-ExeBuild $file $exe
    $e = Get-Best (Resolve-Path $exe).Path @()
    $j = Get-Best ".\target\release\koto.exe" @($file)
    [pscustomobject]@{
        program = $n
        "JIT build ms" = [math]::Round((Get-KotoBuild ".\target\release\koto.exe" $file), 2)
        "exe build ms (incl. link)" = [math]::Round($eb, 1)
        "exe KB" = [math]::Round((Get-Item $exe).Length / 1024, 0)
        "JIT run ms" = [math]::Round($j[1], 1)
        "exe run ms" = [math]::Round($e[1], 1)
        "same result" = ($e[0] -eq $j[0])
    }
}
$aot | Format-Table -AutoSize | Out-String -Width 200

# build-time impact on JIT runs: previous compiler (bench\koto_v2_inline.exe, before AOT) vs current
if (Test-Path bench\koto_v2_inline.exe) {
    $b = foreach ($s in "basics", "simd_basics", "inline_basics", "vec_math", "particles_simd8", "nbody", "vec3_batch_simd") {
        [pscustomobject]@{
            sample = $s
            "v2 build ms" = [math]::Round((Get-KotoBuild ".\bench\koto_v2_inline.exe" "examples\$s.k"), 2)
            "current build ms" = [math]::Round((Get-KotoBuild ".\target\release\koto.exe" "examples\$s.k"), 2)
        }
    }
    $b | Format-Table -AutoSize | Out-String -Width 200
}
Pop-Location
