// Where Visual Studio has link.exe, and the environment that it needs, in koto: the part of the Rust library find-msvc-tools
// that the compiler in Rust uses, for programs for x64 on x64. In this order:
//   1. a developer command prompt, where all is set already
//   2. the newest Visual Studio, from 2017 on (they are listed by a COM object), with the newest Windows SDK (in the registry)
// Not here: Visual Studio 2015, the SDK of Windows 8.1, `vswhere.exe` where there is no such COM object, and other processors.
use "lists.k";
use "process_windows.k";
use "text.k";
use "../examples/arena.k";
use "../examples/file.k";

struct Variable { name: [u8], value: [u8] }
struct Toolchain { link: [u8], lld: [u8], env: [Variable] }             // lld: empty if nobody asked for it yet

fn find_msvc(a: *Arena) -> Option<Toolchain> {
    let prompt = variable(a, "VCINSTALLDIR") != None || variable(a, "VSTEL_MSBuildProjectFullPath") != None;
    if prompt && let Some(t) = from_prompt(a) { return Some(t); }
    from_newest(a)
}

fn from_prompt(a: *Arena) -> Option<Toolchain> {
    let mut arch = variable(a, "VSCMD_ARG_TGT_ARCH");
    if arch == None { arch = arch_of_cl(a); }
    if let Some(x) = arch && x != "x64" { return from_studio(a, variable(a, "VSINSTALLDIR")?); }
    Some(Toolchain { link: in_path(a, "link.exe")?, .. })
}

// what the cl.exe in PATH makes programs for: the last word of the first line that it prints
fn arch_of_cl(a: *Arena) -> Option<[u8]> {
    let Ok(ran) = run_program(a, in_path(a, "cl.exe")?, none()) else { return None; };
    let mut n = 0;
    while n < ran.error.len && ran.error[n] != '\r' && ran.error[n] != '\n' { n += 1; }
    let mut from = n;
    while from > 0 && ran.error[from - 1] != ' ' { from -= 1; }
    match ran.error[from..n] { "x64" => Some("x64"), "x86" => Some("x86"), "ARM64" => Some("arm64"), "ARM" => Some("arm"), _ => None }
}

// ---- Visual Studio

struct Guid { a: u32, b: u16, c: u16, d: [u8; 8] }
static SETUP_CONFIGURATION: Guid = Guid { a: 0x177f0c4a, b: 0x1cd3, c: 0x4de7, d: [0xa3, 0x2c, 0x71, 0xdb, 0xbb, 0x9f, 0xa3, 0x6d] };
static ISETUP_CONFIGURATION2: Guid = Guid { a: 0x26aab78c, b: 0x4a60, c: 0x49d6, d: [0xaf, 0x3b, 0x3c, 0x35, 0xbc, 0x93, 0x36, 0x5d] };

struct SetupConfiguration { vt: *SetupConfigurationVt }
struct SetupConfigurationVt {
    query: fn(*SetupConfiguration, *Guid, **void) -> i32, add_ref: fn(*SetupConfiguration) -> u32, release: fn(*SetupConfiguration) -> u32,
    enum_instances: fn(*SetupConfiguration, **SetupInstances) -> i32,
    current: fn(*SetupConfiguration, **SetupInstance) -> i32,
    for_path: fn(*SetupConfiguration, *u16, **SetupInstance) -> i32,
    enum_all: fn(*SetupConfiguration, **SetupInstances) -> i32,
}
struct SetupInstances { vt: *SetupInstancesVt }
struct SetupInstancesVt {
    query: fn(*SetupInstances, *Guid, **void) -> i32, add_ref: fn(*SetupInstances) -> u32, release: fn(*SetupInstances) -> u32,
    next: fn(*SetupInstances, u32, **SetupInstance, *u32) -> i32,
}
struct SetupInstance { vt: *SetupInstanceVt }
struct SetupInstanceVt {
    query: fn(*SetupInstance, *Guid, **void) -> i32, add_ref: fn(*SetupInstance) -> u32, release: fn(*SetupInstance) -> u32,
    id: fn(*SetupInstance, **u16) -> i32,
    date: fn(*SetupInstance, *i64) -> i32,
    name: fn(*SetupInstance, **u16) -> i32,
    path: fn(*SetupInstance, **u16) -> i32,
    version: fn(*SetupInstance, **u16) -> i32,
}
extern "ole32" fn CoInitializeEx(reserved: *void, how: u32) -> i32;
extern "ole32" fn CoCreateInstance(class: *Guid, outer: *void, context: u32, interface: *Guid, out: **void) -> i32;
extern "oleaut32" fn SysFreeString(s: *u16);

// the newest one that has what is needed
fn from_newest(a: *Arena) -> Option<Toolchain> {
    let done = CoInitializeEx(null, 0);
    if done != 0 && done != 1 { return None; }              // (1: it was done before)
    let mut config: *SetupConfiguration = null;
    if CoCreateInstance(&SETUP_CONFIGURATION, null, 23, &ISETUP_CONFIGURATION2, &config as **void) < 0 { return None; }
    defer config.vt.release(config);
    let mut all: *SetupInstances = null;
    if config.vt.enum_all(config, &all) < 0 { return None; }
    defer all.vt.release(all);
    let mut best: Option<Toolchain> = None;
    let mut newest = 0u64;
    loop {
        let mut one: *SetupInstance = null;
        if all.vt.next(all, 1, &one, null) != 0 || one == null { break; }
        defer one.vt.release(one);
        let mut version: *u16 = null;
        let mut path: *u16 = null;
        if one.vt.version(one, &version) < 0 { continue; }
        defer SysFreeString(version);
        if one.vt.path(one, &path) < 0 { continue; }
        defer SysFreeString(path);
        if let Some(v) = version_number(text_at(a, version)) && v >= newest && let Some(t) = from_studio(a, text_at(a, path)) {
            best = Some(t);
            newest = v;
        }
    }
    best
}

fn text_at(a: *Arena, s: *u16) -> [u8] { if s == null { "" } else { narrow_at(a, s) } }

// "18.3.11222.15" as one number: up to four, of 16 bits each
fn version_number(s: [u8]) -> Option<u64> {
    let mut all = 0u64;
    let mut i = 0;
    for k in 0..4 {
        let mut n = 0u64;
        if k == 0 || i < s.len {
            if k > 0 { i += 1; }                // the point
            let from = i;
            while i < s.len && s[i] >= '0' && s[i] <= '9' { n = min(n * 10 + (s[i] - '0') as u64, 0x10000); i += 1; }
            if i == from || n > 0xFFFF || i < s.len && s[i] != '.' { return None; }
        }
        all = all << 16 | n;
    }
    Some(all)
}

// Visual Studio that is installed in `studio`
fn from_studio(a: *Arena, studio: [u8]) -> Option<Toolchain> {
    let tools = join(a, join(a, studio, "VC\\Tools\\MSVC"), tools_version(a, studio)?);
    let bin = join(a, tools, "bin\\HostX64\\x64");
    if !exists(a, bin) { return None; }
    let mut path: [[u8]] = none();
    let mut lib: [[u8]] = none();
    let mut include: [[u8]] = none();
    add(a, &path, bin);
    add(a, &path, bin);             // (where the DLLs for the compiler itself are: the same for x64 on x64)
    let spectre = if let Some(x) = variable(a, "VSCMD_ARG_VCVARS_SPECTRE") { x == "spectre" } else { false };
    add(a, &lib, join(a, tools, if spectre { "lib\\spectre\\x64" } else { "lib\\x64" }));
    add(a, &include, join(a, tools, "include"));
    if exists(a, join(a, tools, "atlmfc")) {
        add(a, &lib, join(a, tools, "atlmfc\\lib\\x64"));
        add(a, &include, join(a, tools, "atlmfc\\include"));
    }
    if !add_sdk(a, &path, &lib, &include) { return None; }
    let link = join(a, bin, "link.exe");
    if !exists(a, link) { return None; }
    let mut t = Toolchain { link: link, .. };
    add(a, &t.env, with_old(a, "LIB", lib));
    add(a, &t.env, with_old(a, "PATH", path));
    add(a, &t.env, with_old(a, "INCLUDE", include));
    Some(t)
}

// a variable with these directories before those that it has
fn with_old(a: *Arena, name: [u8], new: [[u8]]) -> Variable {
    let old: [u8] = if let Some(x) = variable(a, name) { x } else { "" };
    let mut all = Vec<u8>::new();
    defer free(all.ptr);
    for list in [new, paths_of(a, old)] {
        for dir in list {
            if all.len > 0 { all.push(';'); }
            let mut quoted = false;
            for c in dir { if c == ';' { quoted = true; } }
            if quoted { all.format("\"{}\"", dir); } else { all.append(dir); }
        }
    }
    Variable { name: name, value: keep(a, all[..]) }
}

// which of the compilers in VC\Tools\MSVC
fn tools_version(a: *Arena, studio: [u8]) -> Option<[u8]> {
    if let Some(v) = variable(a, "VCToolsVersion") { return Some(v); }
    let dir = join(a, studio, "VC\\Auxiliary\\Build");
    let first: [u8] = "Microsoft.VCToolsVersion.default.txt";
    if let Some(v) = first_words(a, join(a, dir, first)) { return Some(v); }
    // or `Microsoft.VCToolsVersion.v143.default.txt`: the last by name
    if !is_directory(a, dir) { return None; }
    let mut last: [u8] = "";
    for name in names_in(a, dir) { if after(name, "Microsoft.VCToolsVersion.v") != None && before(name, ".default.txt") != None && name > last { last = name; } }
    if last.len > 0 { return first_words(a, join(a, dir, last)); }
    // or the newest that is there
    let all = join(a, studio, "VC\\Tools\\MSVC");
    let mut best: Option<[u8]> = None;
    let mut newest = 0u64;
    for name in names_in(a, all) {
        let v = if let Some(v) = version_number(name) { v } else { 0 };
        if v >= newest && exists(a, join(a, join(a, all, name), "bin")) { best = Some(name); newest = v; }
    }
    best
}

// a small file without the space at its end
fn first_words(a: *Arena, path: [u8]) -> Option<[u8]> {
    let Ok(text) = read_file(path) else { return None; };
    a.all.push(text.ptr);
    let mut n = text.len;
    while n > 0 && text[n - 1] <= ' ' { n -= 1; }
    Some(text[..n])
}

// ---- the Windows SDK

extern "advapi32" fn RegGetValueW(key: i64, sub: *u16, name: *u16, flags: u32, kind: *u32, out: *void, size: *u32) -> i32;
const LOCAL_MACHINE: i64 = -0x7FFF_FFFE;
const TEXT_WOW64_32: u32 = 0x2_0002;

// a text in HKEY_LOCAL_MACHINE, as programs of 32 bits see it
fn registry(a: *Arena, key: [u8], name: [u8]) -> Option<[u8]> {
    let key = wide(a, key);
    let name = wide(a, name);
    let mut size = 0u32;            // in bytes, with the 0
    if RegGetValueW(LOCAL_MACHINE, key, name, TEXT_WOW64_32, null, null, &size) != 0 { return None; }
    let to = room::<u16>(a, size as i64 / 2 + 1);
    if RegGetValueW(LOCAL_MACHINE, key, name, TEXT_WOW64_32, null, to.ptr, &size) != 0 { return None; }
    Some(narrow_at(a, to.ptr))
}

// The last by name of the directories in `lib` that has `file` in it. Vcvars sorts them so as well.
fn last_with(a: *Arena, lib: [u8], start: [u8], file: [u8]) -> Option<[u8]> {
    let mut last: Option<[u8]> = None;
    for name in names_in(a, lib) {
        let newer = if let Some(x) = last { name > x } else { true };
        if newer && after(name, start) != None && exists(a, join(a, join(a, lib, name), file)) { last = Some(name); }
    }
    last
}

// The C runtime, which has to be there, and the rest of the SDK. It may be in another version: some have only the first.
fn add_sdk(a: *Arena, path: *[[u8]], lib: *[[u8]], include: *[[u8]]) -> bool {
    let Some(root) = registry(a, "SOFTWARE\\Microsoft\\Windows Kits\\Installed Roots", "KitsRoot10") else { return false; };
    let Some(v) = last_with(a, join(a, root, "lib"), "10.", "ucrt") else { return false; };
    add(a, path, join(a, root, format(room, a, "bin\\{}\\x64", v)));
    add(a, include, join(a, root, format(room, a, "include\\{}\\ucrt", v)));
    add(a, lib, join(a, root, format(room, a, "lib\\{}\\ucrt\\x64", v)));

    let mut sdk: [u8] = "";
    let mut version: [u8] = "";
    if let Some(dir) = variable(a, "WindowsSdkDir") && let Some(v) = variable(a, "WindowsSDKVersion") {
        sdk = dir;
        version = v;
        while version.len > 0 && version[version.len - 1] == '\\' { version = version[..version.len - 1]; }
    } else if let Some(dir) = registry(a, "SOFTWARE\\Microsoft\\Microsoft SDKs\\Windows\\v10.0", "InstallationFolder") && let Some(v) = last_with(a, join(a, dir, "lib"), "", "um\\x64\\kernel32.lib") {
        sdk = dir;
        version = v;
    } else { return true; }
    add(a, path, join(a, sdk, "bin\\x64"));
    add(a, lib, join(a, sdk, format(room, a, "lib\\{}\\um\\x64", version)));
    for x in ["um", "cppwinrt", "winrt", "shared"] { add(a, include, join(a, sdk, format(room, a, "include\\{}\\{}", version, x))); }
    true
}
