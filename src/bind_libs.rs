// For `koto bind`: which import library has a function?
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const RUNTIME: [&str; 3] = ["ucrt", "vcruntime", "msvcrt"];
const FIRST: [&str; 10] = ["kernel32", "user32", "gdi32", "shell32", "advapi32", "ole32", "oleaut32", "comdlg32", "comctl32", "winmm"];

// The C runtime first (koto needs no name for it), then the libraries that most programs
// use, then all others of the SDK by name. Each is read when the search gets to it.
pub struct Libs {
    files: Vec<(PathBuf, String, Option<HashSet<Vec<u8>>>)>, // path, name in koto, symbols
}

impl Libs {
    pub fn new() -> Libs {
        let env = crate::link::c_compiler().map_or(Vec::new(), |c| c.1);
        let dirs = env.iter().filter(|(k, _)| k == "LIB").flat_map(|(_, v)| v.split(';'));
        let mut files = Vec::new();
        for f in dirs.filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten() {
            let path = f.path();
            if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lib")) {
                continue;
            }
            let stem = path.file_stem().unwrap().to_string_lossy().to_ascii_lowercase();
            if let Some(k) = RUNTIME.iter().position(|r| *r == stem) {
                files.push((k, stem, path, String::new()));
                continue;
            }
            let sdk = path.components().any(|c| c.as_os_str() == "um");
            // libraries that only collect what others have
            let collects = ["onecore", "mincore", "windowsapp", "api-ms", "ext-ms"].iter().any(|p| stem.starts_with(p));
            if sdk && !collects && !stem.contains("umbrella") {
                let rank = FIRST.iter().position(|x| *x == stem).unwrap_or(FIRST.len()) + RUNTIME.len();
                files.push((rank, stem.clone(), path, stem));
            }
        }
        files.sort();
        Libs { files: files.into_iter().map(|(_, _, path, name)| (path, name, None)).collect() }
    }

    // the name for `extern "name" fn`, or "" for the C runtime
    pub fn find(&mut self, function: &str) -> Option<String> {
        self.files.iter_mut().find_map(|(path, name, symbols)| {
            let symbols = symbols.get_or_insert_with(|| archive_symbols(path).unwrap_or_default());
            symbols.contains(function.as_bytes()).then(|| name.clone())
        })
    }
}

// the first member of a .lib is the list of its symbols: how many, where, and their names
fn archive_symbols(path: &Path) -> Option<HashSet<Vec<u8>>> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0; 68];
    f.read_exact(&mut head).ok()?;
    if &head[..10] != b"!<arch>\n/ " {
        return None;
    }
    let size: usize = std::str::from_utf8(&head[56..66]).ok()?.trim().parse().ok()?;
    let mut data = vec![0; size];
    f.read_exact(&mut data).ok()?;
    let n = u32::from_be_bytes(data.get(..4)?.try_into().unwrap()) as usize;
    Some(data.get(4 + 4 * n..)?.split(|&b| b == 0).filter(|s| !s.is_empty()).map(<[u8]>::to_vec).collect())
}
