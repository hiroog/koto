// Linking koto object files into executables on Linux, with `cc` (gcc or clang): it knows where the C library and what
// starts our `main` are.
use std::path::Path;
use std::process::Command;

pub fn link(obj: &Path, out: &Path, libs: &[String]) -> Result<(), String> {
    let mut cmd = Command::new("cc");
    cmd.arg(obj).arg("-o").arg(out);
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
