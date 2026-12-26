// For the tests of programs in self/ that need Cranelift.

// The folder of koto.exe, with a koto_clif.dll that is made from clif/lib.rs as it is now: `cargo test` alone does not make
// it, as no Rust program uses it.
fn folder_with_clif() -> &'static Path {
    static DONE: std::sync::Once = std::sync::Once::new();
    let d = Path::new(KOTO).parent().unwrap();
    DONE.call_once(|| {
        let mut c = Command::new(env!("CARGO"));
        c.current_dir(root()).args(["build", "--lib", "--target-dir"]).arg(d.parent().unwrap());
        if !cfg!(debug_assertions) {
            c.arg("--release");
        }
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    });
    d
}

// a program as an exe, with the DLL beside it
fn build_with_clif(test: &str, program: &str, flags: &[&str]) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    std::fs::create_dir_all(&d).unwrap();
    let from = folder_with_clif();
    std::fs::copy(from.join("koto_clif.dll"), d.join("koto_clif.dll")).unwrap();
    std::fs::copy(from.join("koto_clif.dll.lib"), d.join("koto_clif.lib")).unwrap();
    let exe = d.join(Path::new(program).with_extension("exe").file_name().unwrap());
    let o = Command::new(KOTO).current_dir(&d).arg("build").arg(root().join(program)).arg("-o").arg(&exe).args(flags).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    exe
}

struct Way {
    name: &'static str,
    flags: &'static [&'static str],
    speed: bool,
    debug: bool,
}
const WAYS: [Way; 3] = [Way { name: "speed", flags: &[], speed: true, debug: false }, Way { name: "debug", flags: &["--debug"], speed: true, debug: true }, Way { name: "none", flags: &["--opt=none"], speed: false, debug: false }];

// what the compiler in Rust makes of it, or its error
fn object(path: &str, way: &Way) -> Result<Vec<u8>, String> {
    let src = std::fs::read_to_string(root().join(path)).unwrap();
    let mut prog = ast::Program::default();
    prog.add_file(path.to_string(), &src);
    trace::GO_ON.set(true); // (the types are not looked at)
    let done = lexer::lex(&src, 0).and_then(|toks| parser::Parser::new(toks).program()).and_then(|p| {
        let files = std::mem::take(&mut prog.files);
        prog = p;
        prog.files = files;
        load_uses(&mut prog, false)?;
        codegen::compile_object(&prog, &codegen::Options { target: codegen::Target::Windows, opt_speed: way.speed, verify: false, print_clif: false, print_asm: false, debug: way.debug })
    });
    trace::GO_ON.set(false);
    trace::TRACE.with(|t| t.take());
    done.map(|o| o.bytes).map_err(|e| e.msg)
}

// Compiles these programs with self/gen.k (`gen_exe`), in all three ways, and compares each object file with the one that the
// compiler in Rust makes. Those that differ stay in the folder of `gen_exe`. None of them has an error. Gives how
// many were compared.
fn compare_objects(gen_exe: &Path, paths: &[String]) -> usize {
    let jobs: Vec<(usize, &[String], &Way)> = WAYS.iter().flat_map(|w| paths.chunks(40).map(move |p| (p, w))).enumerate().map(|(k, (p, w))| (k, p, w)).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = std::sync::Mutex::new((0, Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                while let Some((k, paths, way)) = jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let r = compare_part(gen_exe, *k, paths, way);
                    let mut found = found.lock().unwrap();
                    found.0 += r.0;
                    found.1.extend(r.1);
                }
            });
        }
    });
    let (count, bad) = found.into_inner().unwrap();
    assert!(bad.is_empty(), "{} of {count} differ\n{}", bad.len(), bad.iter().take(12).cloned().collect::<Vec<_>>().join("\n"));
    count
}

fn compare_part(gen_exe: &Path, k: usize, paths: &[String], way: &Way) -> (usize, Vec<String>) {
    let mut want = Vec::new();
    let mut bad = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        match object(path, way) {
            Ok(bytes) => want.push((path, gen_exe.with_file_name(format!("{}_{k}_{i}.obj", way.name)), bytes)),
            Err(e) => bad.push(format!("{path}: {e}")),
        }
    }
    let mut c = Command::new(gen_exe);
    c.current_dir(root()).args(way.flags).arg("--verify");
    for (path, to, _) in &want {
        let _ = std::fs::remove_file(to);
        c.arg(path).arg(to);
    }
    if want.is_empty() {
        return (0, bad);
    }
    let o = c.output().unwrap();
    if !o.status.success() {
        bad.push(format!("{} {}: {}{}", o.status, way.name, String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)));
    }
    for (path, to, want) in &want {
        let got = std::fs::read(to).unwrap_or_default();
        if got == *want {
            let _ = std::fs::remove_file(to);
            continue;
        }
        let at = got.iter().zip(want).take_while(|(g, w)| g == w).count();
        std::fs::write(to.with_extension("rust.obj"), want).unwrap();
        bad.push(format!("{path} {}: {} bytes, want {}; they differ from byte {at} on ({})", way.name, got.len(), want.len(), to.display()));
    }
    (want.len(), bad)
}
