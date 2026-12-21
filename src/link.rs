// Linking koto object files into Windows executables with the MSVC toolchain.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

// koto_rt.lib, built from rt/ by build.rs (the same runtime source the JIT uses)
static RT_LIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/koto_rt.lib"));

#[derive(Clone, Copy, PartialEq)]
pub enum Linker {
    Msvc, // link.exe from Visual Studio / Build Tools
    Lld,  // rust-lld (lld-link flavor) from the Rust toolchain
}

pub struct LinkTimes {
    pub find: Duration,
    pub link: Duration,
}

// Write the embedded runtime library to a cache file once (name keyed by its content).
pub fn runtime_lib() -> std::io::Result<PathBuf> {
    let h = env!("KOTO_RT_HASH"); // computed by build.rs
    let dir = std::env::temp_dir().join("koto");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("koto_rt-{h}.lib"));
    if !path.exists() {
        let tmp = dir.join(format!("koto_rt-{h}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, RT_LIB)?;
        let _ = std::fs::rename(&tmp, &path);
    }
    Ok(path)
}

fn rust_lld() -> Result<PathBuf, String> {
    let out = Command::new("rustc").args(["--print", "sysroot"]).output().map_err(|e| format!("--linker=lld needs rustc on PATH: {e}"))?;
    let sysroot = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let p = Path::new(&sysroot).join("lib/rustlib/x86_64-pc-windows-msvc/bin/rust-lld.exe");
    if p.exists() { Ok(p) } else { Err(format!("rust-lld not found at {}", p.display())) }
}

// Where the linker is and the environment (LIB, PATH) it needs. Finding it asks Visual
// Studio's setup API and the registry (~25 ms), so the answer is cached in %TEMP%\koto
// and searched again only when a cached path no longer exists.
struct Toolchain {
    link: PathBuf,
    lld: Option<PathBuf>,
    env: Vec<(String, String)>,
}

fn cache_file() -> PathBuf {
    std::env::temp_dir().join("koto").join("toolchain.txt")
}

fn load_cached() -> Option<Toolchain> {
    let text = std::fs::read_to_string(cache_file()).ok()?;
    let mut t = Toolchain { link: PathBuf::new(), lld: None, env: Vec::new() };
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("link=") {
            t.link = PathBuf::from(v);
        } else if let Some(v) = line.strip_prefix("lld=") {
            t.lld = Some(PathBuf::from(v));
        } else if let Some((k, v)) = line.strip_prefix("env:").and_then(|kv| kv.split_once('=')) {
            t.env.push((k.to_string(), v.to_string()));
        }
    }
    t.link.exists().then_some(t)
}

fn save_cached(t: &Toolchain) {
    let mut s = format!("link={}\n", t.link.display());
    if let Some(l) = &t.lld {
        s += &format!("lld={}\n", l.display());
    }
    for (k, v) in &t.env {
        s += &format!("env:{k}={v}\n");
    }
    let _ = std::fs::create_dir_all(cache_file().parent().unwrap());
    let _ = std::fs::write(cache_file(), s);
}

fn toolchain(need_lld: bool) -> Result<Toolchain, String> {
    if let Some(t) = load_cached() {
        if !need_lld || t.lld.as_ref().is_some_and(|p| p.exists()) {
            return Ok(t);
        }
    }
    let tool = find_msvc_tools::find_tool("x86_64-pc-windows-msvc", "link.exe")
        .ok_or("MSVC link.exe not found: install Visual Studio (Build Tools) with the C++ workload")?;
    let t = Toolchain {
        link: tool.path().to_path_buf(),
        lld: if need_lld { Some(rust_lld()?) } else { load_cached().and_then(|c| c.lld) },
        env: tool.env().into_iter().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect(),
    };
    save_cached(&t);
    Ok(t)
}

// cl.exe, which is installed with link.exe, and the environment (INCLUDE, LIB, PATH) it needs
pub fn c_compiler() -> Result<(PathBuf, Vec<(String, String)>), String> {
    let t = toolchain(false)?;
    Ok((t.link.with_file_name("cl.exe"), t.env))
}

// `gui`: a Windows-subsystem program (no console window); the C runtime still starts at `main`
pub fn link(obj: &Path, out: &Path, libs: &[String], linker: Linker, gui: bool) -> Result<LinkTimes, String> {
    let t0 = Instant::now();
    let tc = toolchain(linker == Linker::Lld)?;
    let mut cmd = match linker {
        Linker::Msvc => Command::new(&tc.link),
        Linker::Lld => {
            let mut c = Command::new(tc.lld.as_ref().unwrap());
            c.args(["-flavor", "link"]);
            c
        }
    };
    for (k, v) in &tc.env {
        cmd.env(k, v);
    }
    cmd.env("VSLANG", "1033"); // linker messages in English (UTF-8 safe)
    let rt = runtime_lib().map_err(|e| format!("cannot write runtime library: {e}"))?;
    let find = t0.elapsed();

    let t1 = Instant::now();
    if gui {
        cmd.args(["/SUBSYSTEM:WINDOWS", "/ENTRY:mainCRTStartup"]);
    } else {
        cmd.arg("/SUBSYSTEM:CONSOLE");
    }
    cmd.args(["/NOLOGO", "/INCREMENTAL:NO", "/OPT:REF", "/OPT:ICF"])
        .arg(format!("/OUT:{}", out.display()))
        .arg(obj)
        .arg(&rt)
        // C runtime (DLL version): provides the startup code that calls our `main`
        .args(["msvcrt.lib", "vcruntime.lib", "ucrt.lib", "kernel32.lib"]);
    for l in libs {
        cmd.arg(format!("{l}.lib"));
    }
    let o = cmd.output().map_err(|e| format!("cannot run the linker: {e}"))?;
    if !o.status.success() {
        return Err(format!("link failed:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)));
    }
    Ok(LinkTimes { find, link: t1.elapsed() })
}
