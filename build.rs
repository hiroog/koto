// Builds rt/lib.rs, the runtime of koto programs. The compiler embeds it and links it into every executable it produces.
// For Windows it is a no_std static library (koto_rt.lib), for Linux one object file (koto_rt.o).
use std::{env, path::{Path, PathBuf}, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=rt");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
        // With LTO, what it needs of `core` is in its own object file: the rest of the library, 5 MB, can stay out.
        let lib = out.join("koto_rt.a");
        rustc(&lib, &["-Clto=fat"]);
        let names = String::from_utf8(ar(&["t"], &lib, None)).unwrap();
        let ours: Vec<&str> = names.lines().filter(|n| n.starts_with("koto_rt.")).collect();
        assert_eq!(ours.len(), 1, "object files of the runtime: {ours:?}");
        std::fs::write(out.join("koto_rt.o"), ar(&["p"], &lib, Some(ours[0]))).unwrap();
        return;
    }
    let lib = out.join("koto_rt.lib");
    rustc(&lib, &[]);
    // content hash, so the compiler can cache the library on disk under a unique name
    let mut h: u64 = 0xcbf29ce484222325; // FNV-1a
    for b in std::fs::read(&lib).unwrap() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    println!("cargo:rustc-env=KOTO_RT_HASH={h:016x}");
}

fn rustc(out: &Path, more: &[&str]) {
    let rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let target = env::var("TARGET").unwrap();
    let status = Command::new(rustc)
        .args(["--crate-type=staticlib", "--crate-name=koto_rt", "--edition=2024", "-Copt-level=3", "-Cpanic=abort", "-Cdebuginfo=0"])
        .args(more)
        .args(["--target", &target, "rt/lib.rs", "-o"])
        .arg(out)
        .status()
        .expect("failed to run rustc for the koto runtime");
    assert!(status.success(), "building the koto runtime failed");
}

// (`ar` is there wherever gcc or clang can link)
fn ar(what: &[&str], lib: &Path, member: Option<&str>) -> Vec<u8> {
    let o = Command::new("ar").args(what).arg(lib).args(member).output().expect("failed to run `ar` for the koto runtime");
    assert!(o.status.success(), "ar: {}", String::from_utf8_lossy(&o.stderr));
    o.stdout
}
