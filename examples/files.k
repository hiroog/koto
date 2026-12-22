// Files (file.k): writes a list, reads it again, and writes it sorted. What can fail gives a `Result`, and `?` hands
// on the reason. A `Result` cannot be ignored, so a file that was not written does not go unnoticed.
// What follows `//=` on a line is the expected output (tests/run.rs checks them, for the JIT and for an exe).
use "file.k";
use "sort.k";

extern fn getenv(name: *u8) -> *u8;
extern fn remove(path: *u8) -> i32;

// The lines of a text; they are parts of it. After a `\n` at the end there is no other line.
fn lines_of(text: [u8]) -> Vec<[u8]> {
    let mut all: Vec<[u8]> = Vec::new();
    let mut start = 0;
    for c in text, i in 0.. {
        if c == '\n' { all.push(text[start..i]); start = i + 1; }
    }
    if start < text.len { all.push(text[start..]); }
    all
}

// sorts the lines of a file, and says how many there are
fn sort_file(path: [u8]) -> Result<i64, *u8> {
    let text = read_file(path)?;
    defer free(text.ptr);
    let lines = lines_of(text);
    defer free(lines.ptr);
    sort(lines[..], less);
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    for l in lines { out.append(l); out.push('\n'); }
    write_file(path, out[..])?;
    Ok(lines.len)
}

fn show(path: [u8]) {
    match read_file(path) {
        Ok(text) => { print("{} bytes: {}", text.len, text); free(text.ptr); }
        Err(why) => print("cannot read it: {}", why),
    }
}

fn main() -> i64 {
    // a file of our own in the directory for such files
    let temp = getenv("TEMP");
    if temp == null { print("there is no TEMP"); return 1; }
    let mut path: Vec<u8> = Vec::new();
    defer free(path.ptr);
    path.format("{}\\koto files example.txt\0", temp);
    let name = path[..path.len - 1];        // the 0 is for `remove`

    if let Err(why) = write_file(name, "while\nlet\nfn\nmatch\nif") { print("cannot write: {}", why); return 1; }
    show(name);
    //= 21 bytes: while
    //= let
    //= fn
    //= match
    //= if
    match sort_file(name) {
        Ok(n) => print("{} lines", n),      //= 5 lines
        Err(why) => print("cannot sort: {}", why),
    }
    show(name);
    //= 22 bytes: fn
    //= if
    //= let
    //= match
    //= while
    //=
    if remove(path.ptr) != 0 { return 1; }
    show(name);                             //= cannot read it: No such file or directory
    match sort_file("no such directory/a.txt") {
        Ok(_) => {}
        Err(why) => print("cannot sort: {}", why),      //= cannot sort: No such file or directory
    }
    0
}
