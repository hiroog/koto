// Cranelift, by way of clif/lib.rs (koto_clif.dll): what gen.k and body.k make machine code with. Each function there does one
// step; values, blocks, variables and so on are numbers. The enums here have the order that they have there.
// `koto self\gen.k` finds the DLL beside koto.exe; `koto build self\gen.k` needs its import library as koto_clif.lib:
//   copy target\release\koto_clif.dll.lib koto_clif.lib          (on Linux: LIBRARY_PATH, see README.md)
use "types.k";

struct Clif;                // an object file that is being made, and the function that is being made for it
struct Code;                // a function that was made, but is no machine code yet

// For each parameter and result: its `Mach`, + UEXT or SEXT if it is extended. tail: 1 for koto functions, 0 for those of C.
// ON_STACK: a parameter that is a struct, copied to where the arguments are on the stack. `stack` has the size of each.
struct Sig { params: [u8], rets: [u8], tail: i64, stack: [u32] }
const UEXT: u8 = 16;
const SEXT: u8 = 32;
const ON_STACK: u8 = 64;

enum Linkage { Local, Import, Export }

enum Bin { Iadd, Isub, Imul, Sdiv, Udiv, Srem, Urem, Band, Bor, Bxor, Ishl, Sshr, Ushr, Smin, Smax, Umin, Umax, Fadd, Fsub, Fmul, Fdiv, Fmin, Fmax }
enum Imm { Iadd, Imul, Bxor, Ishl, Ushr, Band }
enum Un { Ineg, Bnot, Iabs, Fneg, Fabs, Sqrt, Floor, AnyTrue, AllTrue, HighBits, Ctz }
enum Conv { Ireduce, Uextend, Sextend, FromSint, FromUint, ToSint, ToUint, Fpromote, Fdemote, Bitcast, BitcastLittle, Splat, ToVector }
enum Cmp { Eq, Ne, Slt, Sle, Sgt, Sge, Ult, Ule, Ugt, Uge }
enum Fcmp { Eq, Ne, Lt, Le, Gt, Ge }

// the module
extern "koto_clif" fn cl_open(linux: bool, speed: bool, verify: bool) -> *Clif;
extern "koto_clif" fn cl_close(c: *Clif);
extern "koto_clif" fn cl_declare_fn(c: *Clif, name: *u8, len: i64, l: Linkage, s: *Sig) -> u32;
extern "koto_clif" fn cl_declare_data(c: *Clif, name: *u8, len: i64, l: Linkage, writable: bool) -> u32;
extern "koto_clif" fn cl_declare_text(c: *Clif) -> u32;
extern "koto_clif" fn cl_define_text(c: *Clif, id: u32, bytes: *u8, len: i64);
extern "koto_clif" fn cl_fn_in_data(c: *Clif, id: u32, at: u32);        // a static: first the addresses in it, then its bytes
extern "koto_clif" fn cl_data_in_data(c: *Clif, id: u32, at: u32);
extern "koto_clif" fn cl_define_data(c: *Clif, id: u32, bytes: *u8, len: i64, align: u32);      // null: zeros
extern "koto_clif" fn cl_define_nothing(c: *Clif, id: u32);             // a function that nothing uses

// a function
extern "koto_clif" fn cl_begin(c: *Clif, id: u32, s: *Sig);
extern "koto_clif" fn cl_end(c: *Clif) -> *Code;
extern "koto_clif" fn cl_drop(c: *Clif);
extern "koto_clif" fn cl_free_fn(f: *Code);
extern "koto_clif" fn cl_used_by(f: *Code, out: *u32, room: i64) -> i64;
extern "koto_clif" fn cl_define_fn(c: *Clif, id: u32, f: *Code, name: *u8, len: i64, show: u8) -> i64;       // show: 1: CLIF, 2: machine code
extern "koto_clif" fn cl_verify(c: *Clif, f: *Code);

struct TableFile { path: [u8], before: i64 }
struct TableFn { name: [u8], line: i64, code: i64 }                     // code: from `cl_define_fn`, or -1
extern "koto_clif" fn cl_table(c: *Clif, files: *TableFile, nfiles: i64, fns: *TableFn, nfns: i64) -> u32;
struct Made { bytes: [u8], code_bytes: i64 }                            // the object file, there until `cl_close`
extern "koto_clif" fn cl_finish(c: *Clif, out: *Made);

// what it refers to
extern "koto_clif" fn cl_fn_ref(c: *Clif, id: u32) -> u32;
extern "koto_clif" fn cl_data_ref(c: *Clif, id: u32) -> u32;
extern "koto_clif" fn cl_sig_ref(c: *Clif, s: *Sig) -> u32;
extern "koto_clif" fn cl_fn_ref_as(c: *Clif, f: u32, s: u32) -> u32;

// blocks and variables
extern "koto_clif" fn cl_block(c: *Clif) -> u32;
extern "koto_clif" fn cl_param(c: *Clif, b: u32, m: Mach) -> u32;
extern "koto_clif" fn cl_fn_params(c: *Clif, b: u32);
extern "koto_clif" fn cl_block_param(c: *Clif, b: u32, k: i64) -> u32;
extern "koto_clif" fn cl_block_params(c: *Clif, b: u32) -> i64;
extern "koto_clif" fn cl_switch(c: *Clif, b: u32);
extern "koto_clif" fn cl_cold(c: *Clif, b: u32);
extern "koto_clif" fn cl_seal_all(c: *Clif);
extern "koto_clif" fn cl_var(c: *Clif, m: Mach) -> u32;
extern "koto_clif" fn cl_set(c: *Clif, var: u32, x: u32);
extern "koto_clif" fn cl_get(c: *Clif, var: u32) -> u32;
extern "koto_clif" fn cl_line(c: *Clif, line: u32) -> u32;
extern "koto_clif" fn cl_first_line(c: *Clif);

// the end of a block
extern "koto_clif" fn cl_jump(c: *Clif, to: u32, xs: *u32, n: i64);
extern "koto_clif" fn cl_branch(c: *Clif, x: u32, yes: u32, a: *u32, na: i64, no: u32, b: *u32, nb: i64);
extern "koto_clif" fn cl_table_jump(c: *Clif, x: u32, other: u32, to: *u32, n: i64);
extern "koto_clif" fn cl_return(c: *Clif, xs: *u32, n: i64);
extern "koto_clif" fn cl_trap(c: *Clif);

// calls: how many results; then `cl_result`
extern "koto_clif" fn cl_call(c: *Clif, f: u32, xs: *u32, n: i64) -> i64;
extern "koto_clif" fn cl_call_at(c: *Clif, s: u32, at: u32, xs: *u32, n: i64) -> i64;
extern "koto_clif" fn cl_result(c: *Clif, k: i64) -> u32;

// values
extern "koto_clif" fn cl_int(c: *Clif, m: Mach, x: i64) -> u32;
extern "koto_clif" fn cl_f32(c: *Clif, x: f32) -> u32;
extern "koto_clif" fn cl_f64(c: *Clif, x: f64) -> u32;
extern "koto_clif" fn cl_zero_vector(c: *Clif, m: Mach) -> u32;
extern "koto_clif" fn cl_fn_addr(c: *Clif, f: u32) -> u32;
extern "koto_clif" fn cl_data_addr(c: *Clif, d: u32) -> u32;
extern "koto_clif" fn cl_bin(c: *Clif, op: Bin, x: u32, y: u32) -> u32;
extern "koto_clif" fn cl_imm(c: *Clif, op: Imm, x: u32, k: i64) -> u32;
extern "koto_clif" fn cl_un(c: *Clif, op: Un, x: u32) -> u32;
extern "koto_clif" fn cl_convert(c: *Clif, op: Conv, to: Mach, x: u32) -> u32;
extern "koto_clif" fn cl_icmp(c: *Clif, cc: Cmp, x: u32, y: u32) -> u32;
extern "koto_clif" fn cl_icmp_imm(c: *Clif, cc: Cmp, x: u32, k: i64) -> u32;
extern "koto_clif" fn cl_icmp_imm_u(c: *Clif, cc: Cmp, x: u32, k: i64) -> u32;
extern "koto_clif" fn cl_fcmp(c: *Clif, cc: Fcmp, x: u32, y: u32) -> u32;
extern "koto_clif" fn cl_mach_of(c: *Clif, x: u32) -> Mach;

// vectors
extern "koto_clif" fn cl_lane(c: *Clif, x: u32, k: u8) -> u32;
extern "koto_clif" fn cl_set_lane(c: *Clif, x: u32, y: u32, k: u8) -> u32;
extern "koto_clif" fn cl_select(c: *Clif, m: u32, x: u32, y: u32) -> u32;
extern "koto_clif" fn cl_shuffle(c: *Clif, x: u32, bytes: *u8) -> u32;
extern "koto_clif" fn cl_is_splat(c: *Clif, x: u32) -> bool;

// memory
extern "koto_clif" fn cl_load(c: *Clif, m: Mach, at: u32, off: i32, fixed: bool) -> u32;
extern "koto_clif" fn cl_store(c: *Clif, x: u32, at: u32, off: i32);
extern "koto_clif" fn cl_slot(c: *Clif, size: u32, shift: u8) -> u32;
extern "koto_clif" fn cl_grow_slot(c: *Clif, slot: u32, size: u32, shift: u8);
extern "koto_clif" fn cl_slot_addr(c: *Clif, slot: u32) -> u32;
extern "koto_clif" fn cl_slot_load(c: *Clif, m: Mach, slot: u32, off: i32) -> u32;
extern "koto_clif" fn cl_slot_store(c: *Clif, x: u32, slot: u32, off: i32);

// the runtime: koto_rt.lib, with the number that is in the name of its file (link_windows.k), or koto_rt.o (link_linux.k)
extern "koto_clif" fn cl_runtime(out: *[u8]) -> u64;
