// Builds rt/lib.rs into a no_std static library (koto_rt.lib). The compiler embeds it
// and links it into every executable it produces.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=rt");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
        return; // it is made of Windows functions
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("koto_rt.lib");
    let rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let target = env::var("TARGET").unwrap();
    let status = Command::new(rustc)
        .args(["--crate-type=staticlib", "--crate-name=koto_rt", "--edition=2024", "-Copt-level=3", "-Cpanic=abort", "-Cdebuginfo=0"])
        .args(["--target", &target, "rt/lib.rs", "-o"])
        .arg(&out)
        .status()
        .expect("failed to run rustc for the koto runtime");
    assert!(status.success(), "building the koto runtime failed");
    // content hash, so the compiler can cache the library on disk under a unique name
    let mut h: u64 = 0xcbf29ce484222325; // FNV-1a
    for b in std::fs::read(&out).unwrap() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    println!("cargo:rustc-env=KOTO_RT_HASH={h:016x}");
}
