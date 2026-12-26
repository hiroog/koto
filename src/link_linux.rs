// Linking koto object files into executables on Linux, with `cc` (gcc or clang): it knows where the C library and what
// starts our `main` are.
use std::path::{Path, PathBuf};
use std::process::Command;

// the runtime, built from rt/ by build.rs
static RUNTIME: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/koto_rt.o"));

// `obj`: what is in the object file. It and the runtime are files beside the executable while `cc` runs.
pub fn link(obj: &[u8], out: &Path, libs: &[String]) -> Result<(), String> {
    let files = [("o", obj), ("rt.o", RUNTIME)].map(|(ending, bytes)| {
        let mut name = out.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{}.{ending}", std::process::id()));
        (out.with_file_name(name), bytes)
    });
    let done = files.iter().try_for_each(|(path, bytes)| std::fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display())));
    let done = done.and_then(|_| run(files.each_ref().map(|f| &f.0), out, libs));
    for (path, _) in &files {
        let _ = std::fs::remove_file(path);
    }
    done
}

fn run(files: [&PathBuf; 2], out: &Path, libs: &[String]) -> Result<(), String> {
    let mut cmd = Command::new("cc");
    // without the parts of the runtime that the program does not use
    cmd.args(files).arg("-Wl,--gc-sections").arg("-o").arg(out);
    for l in libs {
        cmd.arg(format!("-l{l}"));
    }
    // `extern fn cos(..)` without a library is a function of the C runtime. Here, those for floats are in a library of their own.
    cmd.arg("-lm");
    let o = cmd.output().map_err(|e| format!("cannot run `cc`: {e} (install gcc or clang)"))?;
    if !o.status.success() {
        return Err(format!("link failed:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)));
    }
    Ok(())
}
