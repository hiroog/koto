// What a crash report needs to know about the program (see rt/crash.rs), kept next to the
// code, never in it:
//  * a table of functions, their machine code and the source line of every part of it
//  * unwind information, with which Windows (and debuggers) find the caller of a function:
//    .pdata/.xdata sections in an object file, RtlAddFunctionTable for the JIT
use crate::ast::SourceFile;
use cranelift_codegen::ir::TrapCode;
use cranelift_codegen::isa::unwind::UnwindInfo;
use cranelift_codegen::isa::TargetIsa;
use cranelift_codegen::CompiledCode;
#[cfg(windows)]
use cranelift_jit::JITModule;
use cranelift_module::{DataDescription, DataId, FuncId, Module};
use cranelift_object::object::{write::Relocation, RelocationEncoding, RelocationFlags, RelocationKind, SectionKind};
use cranelift_object::ObjectProduct;

pub struct Code {
    id: FuncId,
    size: u32,
    unwind: Vec<u8>,          // UNWIND_INFO; empty if the function does not use the stack
    lines: Vec<(u32, u32)>,   // from this offset on: this line
    traps: Vec<(u32, u32)>,   // offset, 1: division by zero, 2: division overflow
}

impl Code {
    // after the function was compiled, before its context is cleared
    pub fn of(id: FuncId, cc: &CompiledCode, isa: &dyn TargetIsa) -> Code {
        let mut unwind = Vec::new();
        if let Ok(Some(UnwindInfo::WindowsX64(u))) = cc.create_unwind_info(isa) {
            if u.emit_size() > 4 {
                unwind.resize(u.emit_size(), 0);
                u.emit(&mut unwind);
            }
        }
        let mut lines: Vec<(u32, u32)> = Vec::new();
        for l in cc.buffer.get_srclocs_sorted() {
            let line = l.loc.as_abs();
            if line.is_default() {
                continue;
            }
            let line = line.bits();
            if lines.last().is_none_or(|&(_, prev)| prev != line) {
                lines.push((l.start, line));
            }
        }
        let traps = cc.buffer.traps().iter().filter_map(|t| match t.code {
            TrapCode::INTEGER_DIVISION_BY_ZERO => Some((t.offset, 1)),
            TrapCode::INTEGER_OVERFLOW => Some((t.offset, 2)),
            _ => None,
        });
        Code { id, size: cc.code_info().total_size, unwind, lines, traps: traps.collect() }
    }
}

fn varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

// `fns`: name, line (counted through all files), and the code of those that have any (an `inline fn` has none)
pub fn define_table(module: &mut dyn Module, files: &[SourceFile], fns: &[(&str, u32, Option<&Code>)]) -> DataId {
    const HEADER: usize = 8;
    const ENTRY: usize = 24;
    let list = HEADER + ENTRY * fns.len();
    let mut b = vec![0u8; list + 8 * files.len()];
    let mut desc = DataDescription::new();
    desc.set_align(8);
    fn put(b: &mut [u8], at: usize, v: u32) {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    let text = |b: &mut Vec<u8>, s: &str| {
        let at = b.len() as u32;
        b.extend(s.bytes().filter(|&c| c != 0));
        b.push(0);
        at
    };
    put(&mut b, 0, fns.len() as u32);
    put(&mut b, 4, files.len() as u32);
    for (k, f) in files.iter().enumerate() {
        put(&mut b, list + 8 * k, f.before);
        let at = text(&mut b, &f.path);
        put(&mut b, list + 8 * k + 4, at);
    }
    for (k, (name, line, code)) in fns.iter().enumerate() {
        let e = HEADER + ENTRY * k;
        put(&mut b, e + 12, *line);
        let at = text(&mut b, name);
        put(&mut b, e + 16, at);
        if let Some(c) = code {
            let f = module.declare_func_in_data(c.id, &mut desc);
            desc.write_function_addr(e as u32, f);
            put(&mut b, e + 8, c.size);
            let at = b.len() as u32;
            put(&mut b, e + 20, at);
            for list in [&c.lines, &c.traps] {
                varint(&mut b, list.len() as u32);
                let mut prev = 0;
                for &(off, v) in list {
                    varint(&mut b, off - prev);
                    varint(&mut b, v);
                    prev = off;
                }
            }
        }
    }
    desc.define(b.into_boxed_slice());
    let id = module.declare_anonymous_data(false, false).unwrap();
    module.define_data(id, &desc).unwrap();
    id
}

// .pdata: (start, end, unwind information) of each function, relative to the image
pub fn unwind_sections(p: &mut ObjectProduct, codes: &[Code]) {
    let xdata = p.object.add_section(vec![], b".xdata".to_vec(), SectionKind::ReadOnlyData);
    let pdata = p.object.add_section(vec![], b".pdata".to_vec(), SectionKind::ReadOnlyData);
    let xsym = p.object.section_symbol(xdata);
    for c in codes.iter().filter(|c| !c.unwind.is_empty()) {
        let info = p.object.append_section_data(xdata, &c.unwind, 4);
        let entry = p.object.append_section_data(pdata, &[0; 12], 4);
        let f = p.function_symbol(c.id);
        for (k, (symbol, addend)) in [(f, 0), (f, c.size as i64), (xsym, info as i64)].into_iter().enumerate() {
            let flags = RelocationFlags::Generic { kind: RelocationKind::ImageOffset, encoding: RelocationEncoding::Generic, size: 32 };
            p.object.add_relocation(pdata, Relocation { offset: entry + k as u64 * 4, symbol, addend, flags }).unwrap();
        }
    }
}

// For the JIT, the same table is made in memory once the code has its addresses. `define`
// comes before the module is finalized, `register` after it.
#[cfg(windows)]
pub fn define_unwind(module: &mut JITModule, codes: &[Code]) -> Option<DataId> {
    let all: Vec<u8> = codes.iter().flat_map(|c| c.unwind.iter().copied()).collect(); // each a multiple of 4 bytes
    if all.is_empty() {
        return None;
    }
    let mut desc = DataDescription::new();
    desc.set_align(4);
    desc.define(all.into_boxed_slice());
    let id = module.declare_anonymous_data(false, false).unwrap();
    module.define_data(id, &desc).unwrap();
    Some(id)
}

#[cfg(windows)]
pub fn register_unwind(module: &JITModule, codes: &[Code], unwind: DataId) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn RtlAddFunctionTable(table: *const [u32; 3], n: u32, base: u64) -> u8;
    }
    let mut info = module.get_finalized_data(unwind).0 as u64;
    let mut entries: Vec<[u64; 3]> = Vec::new();
    for c in codes.iter().filter(|c| !c.unwind.is_empty()) {
        let start = module.get_finalized_function(c.id) as u64;
        entries.push([start, start + c.size as u64, info]);
        info += c.unwind.len() as u64;
    }
    entries.sort();
    let base = entries.iter().flatten().copied().min().unwrap() & !0xFFFF;
    let table: Option<Vec<[u32; 3]>> = entries.iter().map(|e| {
        let r = e.map(|a| u32::try_from(a - base));
        Some([r[0].ok()?, r[1].ok()?, r[2].ok()?])
    }).collect();
    // too far apart for 32-bit offsets: crash reports then lack the callers
    if let Some(t) = table {
        let t = t.leak(); // Windows keeps using it
        unsafe { RtlAddFunctionTable(t.as_ptr(), t.len() as u32, base) };
    }
}
