// Cranelift for self/ (the compiler written in koto), as a DLL with C functions: koto_clif.dll.
//
// It decides nothing. Each function hands one step on to Cranelift, and values, blocks and the like are their numbers
// there. self/clif.k declares all of it, with the enums in the same order as here. What needs the machine code itself, the
// line table and the unwind information, is src/debug.rs, the same file as in the compiler.
//
// The koto side keeps the rules (a module is open while it is used, a function is begun before code is made for it).
// Where Cranelift finds an error, it panics, and the program ends: `extern "C"` lets nothing out.
#![allow(clippy::missing_safety_doc)]

use std::io::Write;
use std::slice::from_raw_parts;

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::immediates::Offset32;
use cranelift_codegen::ir::{self, types, AbiParam, BlockArg, InstBuilder, MemFlagsData, SourceLoc, UserFuncName, Value};
use cranelift_codegen::isa::{self, CallConv};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{default_libcall_names, DataDescription, DataId, FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};

#[allow(dead_code)]
mod ast {
    // what debug.rs needs of src/ast.rs
    pub struct SourceFile {
        pub path: String,
        pub before: u32,
        pub lines: u32,
    }
}
#[allow(dead_code)]
#[path = "../src/debug.rs"]
mod debug;

pub struct Clif {
    // of the function that is being made; it borrows from `func` and `fbc`, so it is always dropped first
    b: Option<FunctionBuilder<'static>>,
    func: Box<ir::Function>,
    fbc: Box<FunctionBuilderContext>,
    module: ObjectModule,
    desc: DataDescription, // of the `static` that is being made
    codes: Vec<debug::Code>,
    code_bytes: usize,
    linux: bool,
    results: Vec<u32>, // of the last call
    out: Vec<u8>,      // the object file
}

impl Clif {
    fn b(&mut self) -> &mut FunctionBuilder<'static> {
        self.b.as_mut().expect("no function was begun")
    }
}

unsafe fn list<'a, T>(p: *const T, n: i64) -> &'a [T] {
    if n == 0 { &[] } else { unsafe { from_raw_parts(p, n as usize) } }
}
unsafe fn text<'a>(p: *const u8, n: i64) -> &'a str {
    std::str::from_utf8(unsafe { list(p, n) }).unwrap()
}
fn val(x: u32) -> Value {
    Value::from_u32(x)
}
fn blk(x: u32) -> ir::Block {
    ir::Block::from_u32(x)
}
unsafe fn vals(p: *const u32, n: i64) -> Vec<Value> {
    unsafe { list(p, n) }.iter().map(|&x| val(x)).collect()
}
unsafe fn args(p: *const u32, n: i64) -> Vec<BlockArg> {
    unsafe { list(p, n) }.iter().map(|&x| BlockArg::Value(val(x))).collect()
}

// `Mach` in self/types.k, and two more that only `cl_convert` knows
const MACHS: [ir::Type; 10] =
    [types::I8, types::I16, types::I32, types::I64, types::F32, types::F64, types::F32X4, types::I32X4, types::I64X2, types::I8X16];
fn mach(m: u8) -> ir::Type {
    MACHS[m as usize]
}

// A signature: its convention (0: that of C, 1: that of koto functions), then a byte for each parameter and result,
// which is its `Mach`, + 16 if it is extended by zeros, + 32 if by its sign. 64 is a struct that is copied to where the
// arguments are on the stack (Linux): its size is the next one in `stack`.
#[repr(C)]
pub struct Sig {
    params: *const u8,
    nparams: i64,
    rets: *const u8,
    nrets: i64,
    tail: i64,
    stack: *const u32,
    nstack: i64,
}
unsafe fn signature(m: &ObjectModule, s: *const Sig) -> ir::Signature {
    let s = unsafe { &*s };
    let mut stack = unsafe { list(s.stack, s.nstack) }.iter();
    let mut param = |&x: &u8| {
        if x == 64 {
            return AbiParam::special(types::I64, ir::ArgumentPurpose::StructArgument(*stack.next().unwrap()));
        }
        let p = AbiParam::new(mach(x & 15));
        match x >> 4 {
            0 => p,
            1 => p.uext(),
            _ => p.sext(),
        }
    };
    let mut sig = m.make_signature();
    if s.tail != 0 {
        sig.call_conv = CallConv::Tail;
    }
    sig.params.extend(unsafe { list(s.params, s.nparams) }.iter().map(&mut param));
    sig.returns.extend(unsafe { list(s.rets, s.nrets) }.iter().map(&mut param));
    sig
}

// ---- the module

// linux: an object file for Linux (ELF) instead of Windows; speed: with Cranelift's optimizations; verify: let it check
// what it is given
#[unsafe(no_mangle)]
pub extern "C" fn cl_open(linux: u8, speed: u8, verify: u8) -> *mut Clif {
    let linux = linux != 0;
    // as `make_isa` in src/codegen.rs
    let mut flags = settings::builder();
    flags.set("opt_level", if speed != 0 { "speed" } else { "none" }).unwrap();
    flags.set("enable_verifier", if verify != 0 { "true" } else { "false" }).unwrap();
    flags.set("use_colocated_libcalls", "false").unwrap();
    flags.set("is_pic", if linux { "true" } else { "false" }).unwrap();
    flags.set("enable_probestack", "true").unwrap();
    flags.set("probestack_strategy", "inline").unwrap();
    let isa = if linux {
        let mut b = isa::lookup_by_name("x86_64-unknown-linux-gnu").unwrap();
        cranelift_native::infer_native_flags(&mut b).unwrap();
        b
    } else {
        cranelift_native::builder().expect("host machine is not supported by Cranelift")
    };
    let isa = isa.finish(settings::Flags::new(flags)).unwrap();
    let module = ObjectModule::new(ObjectBuilder::new(isa, "koto", default_libcall_names()).unwrap());
    let clif = Clif {
        b: None,
        func: Box::new(ir::Function::new()),
        fbc: Box::new(FunctionBuilderContext::new()),
        module,
        desc: DataDescription::new(),
        codes: Vec::new(),
        code_bytes: 0,
        linux,
        results: Vec::new(),
        out: Vec::new(),
    };
    Box::into_raw(Box::new(clif))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_close(c: *mut Clif) {
    let mut c = unsafe { Box::from_raw(c) };
    c.b = None;
}

const LINKAGE: [Linkage; 3] = [Linkage::Local, Linkage::Import, Linkage::Export];

#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_declare_fn(c: &mut Clif, name: *const u8, len: i64, linkage: u8, sig: *const Sig) -> u32 {
    let sig = unsafe { signature(&c.module, sig) };
    c.module.declare_function(unsafe { text(name, len) }, LINKAGE[linkage as usize], &sig).unwrap().as_u32()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_declare_data(c: &mut Clif, name: *const u8, len: i64, linkage: u8, writable: u8) -> u32 {
    c.module.declare_data(unsafe { text(name, len) }, LINKAGE[linkage as usize], writable != 0, false).unwrap().as_u32()
}
// read-only data without a name
#[unsafe(no_mangle)]
pub extern "C" fn cl_declare_text(c: &mut Clif) -> u32 {
    c.module.declare_anonymous_data(false, false).unwrap().as_u32()
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_define_text(c: &mut Clif, id: u32, bytes: *const u8, len: i64) {
    let mut desc = DataDescription::new();
    desc.define(unsafe { list(bytes, len) }.into());
    c.module.define_data(DataId::from_u32(id), &desc).unwrap();
}

// A `static`: first the addresses in it, then its bytes (null: all of them are zero).
#[unsafe(no_mangle)]
pub extern "C" fn cl_fn_in_data(c: &mut Clif, id: u32, at: u32) {
    let f = c.module.declare_func_in_data(FuncId::from_u32(id), &mut c.desc);
    c.desc.write_function_addr(at, f);
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_data_in_data(c: &mut Clif, id: u32, at: u32) {
    let d = c.module.declare_data_in_data(DataId::from_u32(id), &mut c.desc);
    c.desc.write_data_addr(at, d, 0);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_define_data(c: &mut Clif, id: u32, bytes: *const u8, len: i64, align: u32) {
    c.desc.set_align(align as u64);
    if bytes.is_null() {
        c.desc.define_zeroinit(len as usize);
    } else {
        c.desc.define(unsafe { list(bytes, len) }.into());
    }
    c.module.define_data(DataId::from_u32(id), &c.desc).unwrap();
    c.desc = DataDescription::new();
}

// a function that nothing uses: a symbol without code
#[unsafe(no_mangle)]
pub extern "C" fn cl_define_nothing(c: &mut Clif, id: u32) {
    c.module.define_function_bytes(FuncId::from_u32(id), 1, &[], &[]).unwrap();
}

// ---- a function: begun, then ended or dropped

#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_begin(c: &mut Clif, id: u32, sig: *const Sig) {
    c.b = None;
    let sig = unsafe { signature(&c.module, sig) };
    *c.func = ir::Function::with_name_signature(UserFuncName::user(0, id), sig);
    // both are in boxes that stay where they are until `b` is gone
    let (func, fbc): (*mut ir::Function, *mut FunctionBuilderContext) = (&mut *c.func, &mut *c.fbc);
    c.b = Some(unsafe { FunctionBuilder::new(&mut *func, &mut *fbc) });
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_end(c: &mut Clif) -> *mut ir::Function {
    c.b.take().unwrap().finalize(c.module.target_config());
    Box::into_raw(Box::new(std::mem::replace(&mut *c.func, ir::Function::new())))
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_drop(c: &mut Clif) {
    c.b = None;
    *c.fbc = FunctionBuilderContext::new();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_free_fn(f: *mut ir::Function) {
    drop(unsafe { Box::from_raw(f) });
}

// the functions that it calls or takes the address of: how many; the first `room` of them go to `out`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_used_by(f: &ir::Function, out: *mut u32, room: i64) -> i64 {
    let mut n = 0;
    // namespace 0: functions, 1: data (cranelift-module)
    for name in f.params.user_named_funcs().values().filter(|n| n.namespace == 0) {
        if n < room {
            unsafe { *out.add(n as usize) = name.index };
        }
        n += 1;
    }
    n
}

fn say(name: &str, what: &str, more: &dyn std::fmt::Display) {
    let mut out = std::io::stdout().lock();
    let _ = write!(out, "; ---- {name} ({what})\n{more}\n");
}

// Makes the machine code of `f`, which is gone then. Gives its number for `cl_table`. show: 1: print Cranelift's IR, 2: print the
// machine code.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_define_fn(c: &mut Clif, id: u32, f: *mut ir::Function, name: *const u8, len: i64, show: u8) -> i64 {
    let name = unsafe { text(name, len) };
    let mut ctx = c.module.make_context();
    ctx.func = *unsafe { Box::from_raw(f) };
    if show & 1 != 0 {
        say(name, "CLIF", &ctx.func.display());
    }
    ctx.set_disasm(show & 2 != 0);
    let id = FuncId::from_u32(id);
    if let Err(e) = c.module.define_function(id, &mut ctx) {
        panic!("backend error in `{name}`: {e:?}");
    }
    let cc = ctx.compiled_code().unwrap();
    let size = cc.code_info().total_size;
    if let (true, Some(asm)) = (show & 2 != 0, &cc.vcode) {
        say(name, &format!("machine code, {size} bytes"), asm);
    }
    c.code_bytes += size as usize;
    c.codes.push(debug::Code::of(id, cc, c.module.isa()));
    c.codes.len() as i64 - 1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_verify(c: &mut Clif, f: &ir::Function) {
    if let Err(e) = cranelift_codegen::verify_function(f, c.module.isa()) {
        panic!("backend error: {e}");
    }
}

// what the report of a crash needs to know (debug.rs)
#[repr(C)]
pub struct TableFile {
    path: *const u8,
    len: i64,
    before: i64,
}
#[repr(C)]
pub struct TableFn {
    name: *const u8,
    len: i64,
    line: i64,
    code: i64, // from `cl_define_fn`, or -1
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_table(c: &mut Clif, files: *const TableFile, nfiles: i64, fns: *const TableFn, nfns: i64) -> u32 {
    let files: Vec<ast::SourceFile> =
        unsafe { list(files, nfiles) }.iter().map(|f| ast::SourceFile { path: unsafe { text(f.path, f.len) }.to_string(), before: f.before as u32, lines: 0 }).collect();
    let codes = &c.codes;
    let fns: Vec<(&str, u32, Option<&debug::Code>)> =
        unsafe { list(fns, nfns) }.iter().map(|f| (unsafe { text(f.name, f.len) }, f.line as u32, usize::try_from(f.code).ok().map(|k| &codes[k]))).collect();
    debug::define_table(&mut c.module, &files, &fns).as_u32()
}

// The object file, after all is defined. It is there until `cl_close`; nothing else can be done with `c` after this.
#[repr(C)]
pub struct Bytes {
    ptr: *const u8,
    len: i64,
    code_bytes: i64,
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_finish(c: &mut Clif, out: *mut Bytes) {
    c.b = None;
    let isa = cranelift_native::builder().unwrap().finish(settings::Flags::new(settings::builder())).unwrap();
    let next = ObjectModule::new(ObjectBuilder::new(isa, "koto", default_libcall_names()).unwrap());
    let mut product = std::mem::replace(&mut c.module, next).finish();
    if !c.linux {
        debug::unwind_sections(&mut product, &c.codes);
    }
    c.out = product.emit().expect("cannot write object file");
    unsafe { *out = Bytes { ptr: c.out.as_ptr(), len: c.out.len() as i64, code_bytes: c.code_bytes as i64 } };
}

// ---- what a function refers to

#[unsafe(no_mangle)]
pub extern "C" fn cl_fn_ref(c: &mut Clif, id: u32) -> u32 {
    let func = c.b.as_mut().unwrap();
    c.module.declare_func_in_func(FuncId::from_u32(id), func.func).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_data_ref(c: &mut Clif, id: u32) -> u32 {
    let func = c.b.as_mut().unwrap();
    c.module.declare_data_in_func(DataId::from_u32(id), func.func).as_u32()
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_sig_ref(c: &mut Clif, sig: *const Sig) -> u32 {
    let sig = unsafe { signature(&c.module, sig) };
    c.b().import_signature(sig).as_u32()
}
// the same function, called with another signature
#[unsafe(no_mangle)]
pub extern "C" fn cl_fn_ref_as(c: &mut Clif, f: u32, sig: u32) -> u32 {
    let b = c.b();
    let data = b.func.dfg.ext_funcs[ir::FuncRef::from_u32(f)].clone();
    b.import_function(ir::ExtFuncData { signature: ir::SigRef::from_u32(sig), ..data }).as_u32()
}

// ---- blocks and variables

#[unsafe(no_mangle)]
pub extern "C" fn cl_block(c: &mut Clif) -> u32 {
    c.b().create_block().as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_param(c: &mut Clif, b: u32, m: u8) -> u32 {
    c.b().append_block_param(blk(b), mach(m)).as_u32()
}
// the parameters of the function, for its first block
#[unsafe(no_mangle)]
pub extern "C" fn cl_fn_params(c: &mut Clif, b: u32) {
    c.b().append_block_params_for_function_params(blk(b));
}
// parameter k of a block
#[unsafe(no_mangle)]
pub extern "C" fn cl_block_param(c: &mut Clif, b: u32, k: i64) -> u32 {
    c.b().block_params(blk(b))[k as usize].as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_block_params(c: &mut Clif, b: u32) -> i64 {
    c.b().block_params(blk(b)).len() as i64
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_switch(c: &mut Clif, b: u32) {
    c.b().switch_to_block(blk(b));
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_cold(c: &mut Clif, b: u32) {
    c.b().set_cold_block(blk(b));
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_seal_all(c: &mut Clif) {
    c.b().seal_all_blocks();
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_var(c: &mut Clif, m: u8) -> u32 {
    c.b().declare_var(mach(m)).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_set(c: &mut Clif, v: u32, x: u32) {
    c.b().def_var(Variable::from_u32(v), val(x));
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_get(c: &mut Clif, v: u32) -> u32 {
    c.b().use_var(Variable::from_u32(v)).as_u32()
}

// The source line of the code that follows, counted through all files; gives the one before. `cl_first_line`: Cranelift
// keeps lines as the distance from the first one that it sees, so that has to be 0.
#[unsafe(no_mangle)]
pub extern "C" fn cl_line(c: &mut Clif, line: u32) -> u32 {
    let b = c.b();
    let old = b.srcloc();
    b.set_srcloc(SourceLoc::new(line));
    old.bits()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_first_line(c: &mut Clif) {
    c.b().func.params.ensure_base_srcloc(SourceLoc::new(0));
}

// ---- the end of a block

#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_jump(c: &mut Clif, to: u32, xs: *const u32, n: i64) {
    let xs = unsafe { args(xs, n) };
    c.b().ins().jump(blk(to), &xs);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_branch(c: &mut Clif, x: u32, yes: u32, a: *const u32, na: i64, no: u32, b: *const u32, nb: i64) {
    let (a, b) = unsafe { (args(a, na), args(b, nb)) };
    c.b().ins().brif(val(x), blk(yes), &a, blk(no), &b);
}
// x (an i32): 0 goes to the first block, and so on; all others to `other`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_table_jump(c: &mut Clif, x: u32, other: u32, to: *const u32, n: i64) {
    let b = c.b();
    let pool = &mut b.func.dfg.value_lists;
    let other = ir::BlockCall::new(blk(other), [], pool);
    let to: Vec<ir::BlockCall> = unsafe { list(to, n) }.iter().map(|&t| ir::BlockCall::new(blk(t), [], pool)).collect();
    let table = b.create_jump_table(ir::JumpTableData::new(other, &to));
    b.ins().br_table(val(x), table);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_return(c: &mut Clif, xs: *const u32, n: i64) {
    let xs = unsafe { vals(xs, n) };
    c.b().ins().return_(&xs);
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_trap(c: &mut Clif) {
    c.b().ins().trap(ir::TrapCode::unwrap_user(1));
}

// ---- calls: they give the number of results; `cl_result` is result k of the last call

fn called(c: &mut Clif, call: impl FnOnce(&mut FunctionBuilder) -> ir::Inst) -> i64 {
    let b = c.b.as_mut().unwrap();
    let i = call(b);
    c.results.clear();
    c.results.extend(b.func.dfg.inst_results(i).iter().map(|x| x.as_u32()));
    c.results.len() as i64
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_call(c: &mut Clif, f: u32, xs: *const u32, n: i64) -> i64 {
    let xs = unsafe { vals(xs, n) };
    called(c, |b| b.ins().call(ir::FuncRef::from_u32(f), &xs))
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_call_at(c: &mut Clif, sig: u32, at: u32, xs: *const u32, n: i64) -> i64 {
    let xs = unsafe { vals(xs, n) };
    called(c, |b| b.ins().call_indirect(ir::SigRef::from_u32(sig), val(at), &xs))
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_result(c: &Clif, k: i64) -> u32 {
    c.results[k as usize]
}

// ---- values

#[unsafe(no_mangle)]
pub extern "C" fn cl_int(c: &mut Clif, m: u8, x: i64) -> u32 {
    c.b().ins().iconst(mach(m), x).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_f32(c: &mut Clif, x: f32) -> u32 {
    c.b().ins().f32const(x).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_f64(c: &mut Clif, x: f64) -> u32 {
    c.b().ins().f64const(x).as_u32()
}
// a vector of zeros
#[unsafe(no_mangle)]
pub extern "C" fn cl_zero_vector(c: &mut Clif, m: u8) -> u32 {
    let b = c.b();
    let k = b.func.dfg.constants.insert(vec![0u8; 16].into());
    b.ins().vconst(mach(m), k).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_fn_addr(c: &mut Clif, f: u32) -> u32 {
    c.b().ins().func_addr(types::I64, ir::FuncRef::from_u32(f)).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_data_addr(c: &mut Clif, d: u32) -> u32 {
    c.b().ins().symbol_value(types::I64, ir::GlobalValue::from_u32(d)).as_u32()
}

// `Bin` in self/clif.k
#[unsafe(no_mangle)]
pub extern "C" fn cl_bin(c: &mut Clif, op: u8, x: u32, y: u32) -> u32 {
    let (x, y) = (val(x), val(y));
    let ins = c.b().ins();
    let r = match op {
        0 => ins.iadd(x, y),
        1 => ins.isub(x, y),
        2 => ins.imul(x, y),
        3 => ins.sdiv(x, y),
        4 => ins.udiv(x, y),
        5 => ins.srem(x, y),
        6 => ins.urem(x, y),
        7 => ins.band(x, y),
        8 => ins.bor(x, y),
        9 => ins.bxor(x, y),
        10 => ins.ishl(x, y),
        11 => ins.sshr(x, y),
        12 => ins.ushr(x, y),
        13 => ins.smin(x, y),
        14 => ins.smax(x, y),
        15 => ins.umin(x, y),
        16 => ins.umax(x, y),
        17 => ins.fadd(x, y),
        18 => ins.fsub(x, y),
        19 => ins.fmul(x, y),
        20 => ins.fdiv(x, y),
        21 => ins.fmin(x, y),
        22 => ins.fmax(x, y),
        _ => panic!("cl_bin: {op}"),
    };
    r.as_u32()
}

// `Imm`: with a number that is known
#[unsafe(no_mangle)]
pub extern "C" fn cl_imm(c: &mut Clif, op: u8, x: u32, k: i64) -> u32 {
    let x = val(x);
    let ins = c.b().ins();
    let r = match op {
        0 => ins.iadd_imm_s(x, k),
        1 => ins.imul_imm_s(x, k),
        2 => ins.bxor_imm_s(x, k),
        3 => ins.ishl_imm_u(x, k),
        4 => ins.ushr_imm_u(x, k),
        5 => ins.band_imm_s(x, k),
        _ => panic!("cl_imm: {op}"),
    };
    r.as_u32()
}

// `Un`
#[unsafe(no_mangle)]
pub extern "C" fn cl_un(c: &mut Clif, op: u8, x: u32) -> u32 {
    let x = val(x);
    let ins = c.b().ins();
    let r = match op {
        0 => ins.ineg(x),
        1 => ins.bnot(x),
        2 => ins.iabs(x),
        3 => ins.fneg(x),
        4 => ins.fabs(x),
        5 => ins.sqrt(x),
        6 => ins.floor(x),
        7 => ins.vany_true(x),
        8 => ins.vall_true(x),
        9 => ins.vhigh_bits(types::I32, x),
        10 => ins.ctz(x),
        _ => panic!("cl_un: {op}"),
    };
    r.as_u32()
}

// `Conv`: to another machine type
#[unsafe(no_mangle)]
pub extern "C" fn cl_convert(c: &mut Clif, op: u8, to: u8, x: u32) -> u32 {
    let (t, x) = (mach(to), val(x));
    let ins = c.b().ins();
    let r = match op {
        0 => ins.ireduce(t, x),
        1 => ins.uextend(t, x),
        2 => ins.sextend(t, x),
        3 => ins.fcvt_from_sint(t, x),
        4 => ins.fcvt_from_uint(t, x),
        5 => ins.fcvt_to_sint_sat(t, x),
        6 => ins.fcvt_to_uint_sat(t, x),
        7 => ins.fpromote(t, x),
        8 => ins.fdemote(t, x),
        9 => ins.bitcast(t, MemFlagsData::new(), x),
        // between vectors with other lanes
        10 => ins.bitcast(t, MemFlagsData::new().with_endianness(ir::Endianness::Little), x),
        11 => ins.splat(t, x),
        12 => ins.scalar_to_vector(t, x),
        _ => panic!("cl_convert: {op}"),
    };
    r.as_u32()
}

// `Cmp`
const INT_CMP: [IntCC; 10] = [
    IntCC::Equal,
    IntCC::NotEqual,
    IntCC::SignedLessThan,
    IntCC::SignedLessThanOrEqual,
    IntCC::SignedGreaterThan,
    IntCC::SignedGreaterThanOrEqual,
    IntCC::UnsignedLessThan,
    IntCC::UnsignedLessThanOrEqual,
    IntCC::UnsignedGreaterThan,
    IntCC::UnsignedGreaterThanOrEqual,
];
const FLOAT_CMP: [FloatCC; 6] =
    [FloatCC::Equal, FloatCC::NotEqual, FloatCC::LessThan, FloatCC::LessThanOrEqual, FloatCC::GreaterThan, FloatCC::GreaterThanOrEqual];
#[unsafe(no_mangle)]
pub extern "C" fn cl_icmp(c: &mut Clif, cc: u8, x: u32, y: u32) -> u32 {
    c.b().ins().icmp(INT_CMP[cc as usize], val(x), val(y)).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_icmp_imm(c: &mut Clif, cc: u8, x: u32, k: i64) -> u32 {
    c.b().ins().icmp_imm_s(INT_CMP[cc as usize], val(x), k).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_icmp_imm_u(c: &mut Clif, cc: u8, x: u32, k: i64) -> u32 {
    c.b().ins().icmp_imm_u(INT_CMP[cc as usize], val(x), k).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_fcmp(c: &mut Clif, cc: u8, x: u32, y: u32) -> u32 {
    c.b().ins().fcmp(FLOAT_CMP[cc as usize], val(x), val(y)).as_u32()
}

// the `Mach` of a value
#[unsafe(no_mangle)]
pub extern "C" fn cl_mach_of(c: &mut Clif, x: u32) -> u8 {
    let t = c.b().func.dfg.value_type(val(x));
    MACHS.iter().position(|&m| m == t).unwrap() as u8
}

// ---- vectors

#[unsafe(no_mangle)]
pub extern "C" fn cl_lane(c: &mut Clif, x: u32, k: u8) -> u32 {
    c.b().ins().extractlane(val(x), k).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_set_lane(c: &mut Clif, x: u32, y: u32, k: u8) -> u32 {
    c.b().ins().insertlane(val(x), val(y), k).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_select(c: &mut Clif, m: u32, x: u32, y: u32) -> u32 {
    c.b().ins().bitselect(val(m), val(x), val(y)).as_u32()
}
// `x`: an I8X16; `bytes`: which of its 16 bytes, for each of the 16
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cl_shuffle(c: &mut Clif, x: u32, bytes: *const u8) -> u32 {
    let b = c.b();
    let imm = b.func.dfg.immediates.push(ir::ConstantData::from(unsafe { list(bytes, 16) }.to_vec()));
    b.ins().shuffle(val(x), val(x), imm).as_u32()
}
// is it one value in all lanes, made by a `splat`?
#[unsafe(no_mangle)]
pub extern "C" fn cl_is_splat(c: &mut Clif, x: u32) -> u8 {
    let dfg = &c.b().func.dfg;
    dfg.value_def(val(x)).inst().is_some_and(|i| dfg.insts[i].opcode() == ir::Opcode::Splat) as u8
}

// ---- memory

// fixed: it is never written after it was read once
#[unsafe(no_mangle)]
pub extern "C" fn cl_load(c: &mut Clif, m: u8, at: u32, off: i32, fixed: u8) -> u32 {
    let mut flags = MemFlagsData::trusted();
    if fixed != 0 {
        flags = flags.with_readonly(true).with_can_move(true);
    }
    c.b().ins().load(mach(m), flags, val(at), Offset32::new(off)).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_store(c: &mut Clif, x: u32, at: u32, off: i32) {
    c.b().ins().store(MemFlagsData::trusted(), val(x), val(at), Offset32::new(off));
}
// a place of `size` bytes on the stack, at a multiple of `1 << shift`
#[unsafe(no_mangle)]
pub extern "C" fn cl_slot(c: &mut Clif, size: u32, shift: u8) -> u32 {
    c.b().create_sized_stack_slot(ir::StackSlotData::new(ir::StackSlotKind::ExplicitSlot, size, shift)).as_u32()
}
// make it large enough for this as well
#[unsafe(no_mangle)]
pub extern "C" fn cl_grow_slot(c: &mut Clif, slot: u32, size: u32, shift: u8) {
    let slot = &mut c.b().func.sized_stack_slots[ir::StackSlot::from_u32(slot)];
    slot.size = slot.size.max(size);
    slot.align_shift = slot.align_shift.max(shift);
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_slot_addr(c: &mut Clif, slot: u32) -> u32 {
    c.b().ins().stack_addr(types::I64, ir::StackSlot::from_u32(slot), 0).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_slot_load(c: &mut Clif, m: u8, slot: u32, off: i32) -> u32 {
    c.b().ins().stack_load(types::I64, mach(m), ir::StackSlot::from_u32(slot), off).as_u32()
}
#[unsafe(no_mangle)]
pub extern "C" fn cl_slot_store(c: &mut Clif, x: u32, slot: u32, off: i32) {
    c.b().ins().stack_store(types::I64, val(x), ir::StackSlot::from_u32(slot), off);
}

// ---- for link_windows.k and link_linux.k: the runtime, as build.rs makes it. koto has no way to put a file into an exe, so it is here.
// Gives the number that its file has in its name.
#[cfg(windows)]
#[unsafe(no_mangle)]
pub extern "C" fn cl_runtime(out: &mut [usize; 2]) -> u64 {
    static LIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/koto_rt.lib"));
    *out = [LIB.as_ptr() as usize, LIB.len()];
    u64::from_str_radix(env!("KOTO_RT_HASH"), 16).unwrap()
}
#[cfg(not(windows))]
#[unsafe(no_mangle)]
pub extern "C" fn cl_runtime(out: &mut [usize; 2]) -> u64 {
    static OBJ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/koto_rt.o"));
    *out = [OBJ.as_ptr() as usize, OBJ.len()];
    0 // (only on Windows it stays there as a file)
}
