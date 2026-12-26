// Linux, for link_linux.k and koto.k: other programs, with all that they print, and the standard error. (process_windows.k
// is what Windows needs for the same.)
use "system_linux.k";
use "../examples/arena.k";
use "../examples/file.k";
use "../examples/file_linux.k";

extern fn write(fd: i32, from: *void, n: i64) -> i64;
extern fn read(fd: i32, to: *void, n: i64) -> i64;
extern fn open(path: *u8, flags: i32) -> i32;
extern fn close(fd: i32) -> i32;
extern fn pipe2(ends: *i32, flags: i32) -> i32;             // [0] is read, [1] is written
extern fn dup2(from: i32, to: i32) -> i32;
extern fn poll(all: *Waiting, n: i64, ms: i32) -> i32;
extern fn fork() -> i32;
extern fn execvp(program: *u8, args: **u8) -> i32;
extern fn waitpid(child: i32, status: *i32, options: i32) -> i32;
extern fn _exit(code: i32) -> !;

struct Waiting { fd: i32, events: i16, got: i16 }

const EINTR = 4;                                            // a signal came first: once more
const READ_WRITE: i32 = 2;
const CLOEXEC: i32 = 0x80000;                               // closed in a program that is started
const READABLE: i16 = 1;

// (`write` may take only a part; if it fails, there is nobody to tell)
fn write_error(a: *Arena, text: [u8]) {
    let mut rest = text;
    while rest.len > 0 {
        let n = write(2, rest.ptr, rest.len);
        if n > 0 { rest = rest[n..]; } else if n == 0 || error_number() != EINTR { return; }
    }
}

// code: 0 if it ended with that; anything else is a failure or a signal
struct Ran { code: i32, out: [u8], error: [u8] }

// Runs `program` (a path, or a name that is looked up in PATH), without input, until it ends. Err: why it does not start.
fn run_program(a: *Arena, program: [u8], args: [[u8]]) -> Result<Ran, *u8> {
    let line = room::<*u8>(a, args.len + 2);                // with a null after the last
    line[0] = with_zero(a, program);
    for x in args, k in 1.. { line[k] = with_zero(a, x); }

    // (if we were started without a standard output, 0 to 2 are free: they must not become pipes)
    let mut nothing = 0;
    while nothing >= 0 && nothing < 3 { nothing = open("/dev/null", READ_WRITE | CLOEXEC); }
    if nothing < 0 { return Err(why_not()); }
    defer close(nothing);
    let mut ends = [[-1i32; 2]; 3];                         // its output, its errors, and why it does not start
    defer { for e in ends { for fd in e { if fd >= 0 { close(fd); } } } }
    for mut e in ends { if pipe2(&e[0], CLOEXEC) != 0 { return Err(why_not()); } }

    let child = fork();
    if child < 0 { return Err(why_not()); }
    if child == 0 {
        // the new program, from here on: it does not come back
        if dup2(nothing, 0) >= 0 && dup2(ends[0][1], 1) >= 0 && dup2(ends[1][1], 2) >= 0 { execvp(line[0], line.ptr); }
        let why = error_number();
        write(ends[2][1], &why, 4);
        _exit(127);
    }
    for mut e in ends { close(e[1]); e[1] = -1; }
    let mut why = 0i32;
    let mut n = read(ends[2][0], &why, 4);                  // nothing: that end was closed when the program started
    while n < 0 && error_number() == EINTR { n = read(ends[2][0], &why, 4); }

    // both at once: the program waits when one of them is full
    let mut out = Vec<u8>::new();
    let mut error = Vec<u8>::new();
    defer { free(out.ptr); free(error.ptr); }
    let mut pipes = [Waiting { fd: ends[0][0], events: READABLE, .. }, Waiting { fd: ends[1][0], events: READABLE, .. }];
    let part = alloc::<u8>(4096);
    defer free(part);
    while pipes[0].fd >= 0 || pipes[1].fd >= 0 {            // (`poll` leaves out what is less than 0)
        if poll(&pipes[0], 2, -1) < 0 { if error_number() == EINTR { continue; } break; }
        for mut p in pipes, k in 0.. {
            if p.got == 0 { continue; }
            let n = read(p.fd, part, 4096);
            if n > 0 { if k == 0 { out.append(part[0..n]); } else { error.append(part[0..n]); } } else if n == 0 || error_number() != EINTR { p.fd = -1; }
        }
    }
    let mut status = 0i32;
    while waitpid(child, &status, 0) < 0 && error_number() == EINTR { }
    if n > 0 { return Err(strerror(why)); }
    Ok(Ran { code: status, out: keep(a, out[..]), error: keep(a, error[..]) })
}
