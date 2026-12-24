// Prints the syntax trees of koto files.
//   koto self\parse.k -- examples\window.k
//   koto self\parse.k -- --time 200 examples\window.k     (parses them 200 times and says how long the best took)
// The form is that of `{:?}` in Rust without the names of the fields, with 3:14 for a place and all bits of
// an f64: Expr(Int(5, None, Decimal), 3:14). tests/parser.rs compares it with what src/parser.rs gives.
use "lexer.k";
use "ast.k";
use "parser.k";
use "../examples/file.k";
use "../examples/arena.k";

type Out = *Vec<u8>;

// what stands between two values
fn sep(o: Out) { o.append(", "); }

fn list<T>(o: Out, all: [T], one: fn(Out, T)) {
    o.push('[');
    for x in all, i in 0.. { if i > 0 { sep(o); } one(o, x); }
    o.push(']');
}
fn option<T>(o: Out, x: Option<T>, one: fn(Out, T)) {
    let Some(v) = x else { o.append("None"); return; };
    o.append("Some(");
    one(o, v);
    o.push(')');
}

fn text(o: Out, s: [u8]) { o.format("\"{}\"", s); }
fn byte_of(o: Out, c: u8) { o.format("{}", c); }
fn texts(o: Out, all: [[u8]]) { list(o, all, text); }
fn place(o: Out, p: Pos) { o.format("{}:{}", p.line, p.col); }
fn num(o: Out, n: Num) { o.format("{}", n); }
fn op_name(o: Out, op: BinOp) { o.format("{}", op); }

// `, place)`: how most things end
fn end(o: Out, p: Pos) { sep(o); place(o, p); o.push(')'); }

fn ty_of(o: Out, t: *Type) {
    match t {
        Type::Named(name, pos) => { o.append("Named("); text(o, name); end(o, pos); }
        Type::Of(name, args, pos) => { o.append("Of(("); text(o, name); sep(o); list(o, args, ty_of); end(o, pos); o.push(')'); }
        Type::Ptr(x) => { o.append("Ptr("); ty_of(o, x); o.push(')'); }
        Type::Fn(all, back) => { o.append("Fn("); list(o, all, ty_of); sep(o); option(o, back, ty_of); o.push(')'); }
        Type::Array(x, n) => { o.append("Array("); ty_of(o, x); sep(o); tree(o, n); o.push(')'); }
        Type::List(x) => { o.append("List("); ty_of(o, x); o.push(')'); }
        Type::Slice(x) => { o.append("Slice("); ty_of(o, x); o.push(')'); }
        Type::Never | Type::Unit => o.format("{}", t[0]),
    }
}

fn field(o: Out, f: Field) { o.push('('); text(o, f.name); sep(o); ty_of(o, f.ty); o.push(')'); }
fn field_value(o: Out, f: FieldValue) { o.push('('); text(o, f.name); sep(o); tree(o, f.value); o.push(')'); }

fn block_of(o: Out, b: Block) { o.append("Block("); list(o, b.stmts, statement); sep(o); option(o, b.tail, tree); o.push(')'); }

fn arm(o: Out, a: Arm) { o.append("Arm("); pat(o, a.pat); sep(o); place(o, a.pos); sep(o); tree(o, a.body); o.push(')'); }

fn one_pat(o: Out, x: OnePattern) { o.push('('); pat(o, x.pat); end(o, x.pos); }
fn field_pat(o: Out, f: FieldPattern) { o.push('('); text(o, f.name); sep(o); pat(o, f.pat); end(o, f.pos); }

fn pat(o: Out, x: Pattern) {
    match x {
        Pattern::Any | Pattern::Else => o.format("{}", x),
        Pattern::Name(name, mutable) => { o.append("Name("); text(o, name); o.format(", {})", mutable); }
        Pattern::Value(e) => { o.append("Value("); tree(o, e); o.push(')'); }
        Pattern::Range(a, b, last) => { o.append("Range("); tree(o, a); sep(o); tree(o, b); o.format(", {})", last); }
        Pattern::Variant(v) => {
            o.append("Variant(VariantPat(");
            text(o, v.ty);
            sep(o);
            text(o, v.name);
            o.format(", {}, ", v.form);
            list(o, v.fields, field_pat);
            o.format(", {}))", v.rest);
        }
        Pattern::Or(all) => { o.append("Or("); list(o, all, one_pat); o.push(')'); }
    }
}

fn for_item(o: Out, f: ForItem) { o.append("ForItem("); text(o, f.name); o.format(", {}, ", f.mutable); tree(o, f.over); o.format(", {}", f.number); end(o, f.pos); }

fn statement(o: Out, s: *Stmt) {
    match s {
        Stmt::Let { name, mutable, ty, init, pos } => {
            o.append("Let(");
            text(o, name);
            o.format(", {}, ", mutable);
            option(o, ty, ty_of);
            sep(o);
            tree(o, init);
            end(o, pos);
        }
        Stmt::LetElse(l) => {
            o.append("LetElse(LetElse(");
            pat(o, l.pat);
            sep(o);
            place(o, l.pat_pos);
            sep(o);
            option(o, l.ty, ty_of);
            sep(o);
            tree(o, l.init);
            sep(o);
            block_of(o, l.els);
            sep(o);
            place(o, l.els_pos);
            end(o, l.pos);
            o.push(')');
        }
        Stmt::Assign { target, op, value, pos } => {
            o.append("Assign(");
            tree(o, target);
            sep(o);
            option(o, op, op_name);
            sep(o);
            tree(o, value);
            end(o, pos);
        }
        Stmt::Expr(e) => { o.append("Expr("); tree(o, e); o.push(')'); }
        Stmt::Ended(e) => { o.append("Ended("); tree(o, e); o.push(')'); }
        Stmt::While { cond, body } => { o.append("While("); tree(o, cond); sep(o); block_of(o, body); o.push(')'); }
        Stmt::Loop { body } => { o.append("Loop("); block_of(o, body); o.push(')'); }
        Stmt::For { var, start, end: last, body, pos } => {
            o.append("For(");
            text(o, var);
            sep(o);
            tree(o, start);
            sep(o);
            tree(o, last);
            sep(o);
            block_of(o, body);
            end(o, pos);
        }
        Stmt::ForEach { items, body, pos } => { o.append("ForEach("); list(o, items, for_item); sep(o); block_of(o, body); end(o, pos); }
        Stmt::Break(pos) => { o.append("Break("); place(o, pos); o.push(')'); }
        Stmt::Continue(pos) => { o.append("Continue("); place(o, pos); o.push(')'); }
        Stmt::Return(e, pos) => { o.append("Return("); option(o, e, tree); end(o, pos); }
        Stmt::Defer(b, pos) => { o.append("Defer("); block_of(o, b[0]); end(o, pos); }
    }
}

// `Name(a, b)` for the kinds that have only expressions
fn trees(o: Out, name: [u8], all: [*Expr]) {
    o.append(name);
    o.push('(');
    for x in all, i in 0.. { if i > 0 { sep(o); } tree(o, x); }
    o.push(')');
}

fn tree(o: Out, e: *Expr) {
    o.append("Expr(");
    match e.kind {
        ExprKind::Int(n, suffix, digits) => { o.format("Int({}, ", n); option(o, suffix, num); o.format(", {})", digits); }
        ExprKind::Float(x, suffix) => { o.format("Float({:016x}, ", (&x as *u64)[0]); option(o, suffix, num); o.push(')'); }
        ExprKind::Bool(b) => o.format("Bool({})", b),
        ExprKind::Null => o.append("Null"),
        ExprKind::Str(s) => { o.append("Str("); list(o, s, byte_of); o.push(')'); }
        ExprKind::Var(name) => { o.append("Var("); text(o, name); o.push(')'); }
        ExprKind::Binary(op, a, b) => { o.format("Binary({}, ", op); tree(o, a); sep(o); tree(o, b); o.push(')'); }
        ExprKind::Unary(op, a) => { o.format("Unary({}, ", op); tree(o, a); o.push(')'); }
        ExprKind::Call { name, type_args, args } => { o.append("Call("); text(o, name); sep(o); list(o, type_args, ty_of); sep(o); list(o, args, tree); o.push(')'); }
        ExprKind::CallPtr(f, args) => { o.append("CallPtr("); tree(o, f); sep(o); list(o, args, tree); o.push(')'); }
        ExprKind::Field(a, name) => { o.append("Field("); tree(o, a); sep(o); text(o, name); o.push(')'); }
        ExprKind::Index(a, k) => trees(o, "Index", [a, k][..]),
        ExprKind::SliceOf(a, from, to) => { o.append("SliceOf("); tree(o, a); sep(o); option(o, from, tree); sep(o); option(o, to, tree); o.push(')'); }
        ExprKind::StructLit { name, fields, rest } => { o.append("StructLit("); text(o, name); sep(o); list(o, fields, field_value); o.format(", {})", rest); }
        ExprKind::Variant(v) => {
            o.append("Variant(VariantLit(");
            text(o, v.ty);
            sep(o);
            text(o, v.name);
            o.format(", {}, ", v.form);
            list(o, v.fields, field_value);
            o.format(", {}))", v.rest);
        }
        ExprKind::Cast(a, t) => { o.append("Cast("); tree(o, a); sep(o); ty_of(o, t); o.push(')'); }
        ExprKind::If { cond, then, els } => { o.append("If("); tree(o, cond); sep(o); block_of(o, then); sep(o); option(o, els, tree); o.push(')'); }
        ExprKind::Match(on, arms) => { o.append("Match("); tree(o, on); sep(o); list(o, arms, arm); o.push(')'); }
        ExprKind::Block(b) => { o.append("Block("); block_of(o, b); o.push(')'); }
        ExprKind::Try(a) => trees(o, "Try", [a][..]),
        ExprKind::AddrOf(a) => trees(o, "AddrOf", [a][..]),
        ExprKind::ArrayLit(all) => { o.append("ArrayLit("); list(o, all, tree); o.push(')'); }
        ExprKind::ArrayRepeat(x, n) => trees(o, "ArrayRepeat", [x, n][..]),
    }
    end(o, e.pos);
}

fn use_of(o: Out, u: *UseDef) { o.append("UseDef("); text(o, u.path); sep(o); option(o, u.alias, text); sep(o); texts(o, u.headers); end(o, u.pos); }
fn type_of(o: Out, t: *TypeDef) { o.append("TypeDef("); text(o, t.name); sep(o); ty_of(o, t.ty); end(o, t.pos); }
fn const_of(o: Out, c: *ConstDef) { o.append("ConstDef("); text(o, c.name); sep(o); option(o, c.ty, ty_of); sep(o); tree(o, c.value); end(o, c.pos); }
fn static_of(o: Out, s: *StaticDef) {
    o.append("StaticDef(");
    text(o, s.name);
    o.format(", {}, ", s.mutable);
    ty_of(o, s.ty);
    sep(o);
    option(o, s.init, tree);
    end(o, s.pos);
}
fn struct_of(o: Out, s: *StructDef) {
    o.append("StructDef(");
    text(o, s.name);
    sep(o);
    texts(o, s.params);
    sep(o);
    list(o, s.fields, field);
    o.format(", {}", s.opaque);
    end(o, s.pos);
}
fn variant_of(o: Out, v: VariantDef) { o.append("VariantDef("); text(o, v.name); sep(o); list(o, v.fields, field); sep(o); option(o, v.value, tree); end(o, v.pos); }
fn enum_of(o: Out, e: *EnumDef) {
    o.append("EnumDef(");
    text(o, e.name);
    sep(o);
    texts(o, e.params);
    sep(o);
    option(o, e.tag, ty_of);
    sep(o);
    list(o, e.variants, variant_of);
    end(o, e.pos);
}
fn param(o: Out, p: Param) { o.append("Param("); text(o, p.name); o.format(", {}, ", p.mutable); ty_of(o, p.ty); o.push(')'); }
fn fn_of(o: Out, f: *FnDef) {
    o.format("FnDef({}, {}, ", f.inlined, f.c_abi);
    text(o, f.name);
    sep(o);
    texts(o, f.types);
    sep(o);
    list(o, f.params, param);
    sep(o);
    option(o, f.ret, ty_of);
    sep(o);
    block_of(o, f.body);
    end(o, f.pos);
}
fn extern_of(o: Out, f: *ExternDef) {
    o.append("ExternDef(");
    option(o, f.lib, text);
    sep(o);
    text(o, f.name);
    sep(o);
    list(o, f.params, param);
    sep(o);
    option(o, f.ret, ty_of);
    end(o, f.pos);
}

fn show(o: Out, p: *Program) {
    o.append("Program(");
    list(o, p.uses, use_of);
    o.append(", [], [], ");             // (files and links: src/main.rs fills them later)
    list(o, p.types, type_of);
    sep(o);
    list(o, p.consts, const_of);
    sep(o);
    list(o, p.statics, static_of);
    sep(o);
    list(o, p.structs, struct_of);
    sep(o);
    list(o, p.enums, enum_of);
    sep(o);
    list(o, p.fns, fn_of);
    sep(o);
    list(o, p.externs, extern_of);
    o.append(")\n");
}

fn number_in(s: [u8]) -> i64 { let mut n = 0; for c in s { n = n * 10 + (c - '0') as i64; } n }

// lexes and parses it: the two times are added to `times`
fn read(a: *Arena, source: [u8], times: *[f64; 2]) -> Result<*Program, Fault> {
    let start = clock();
    let mut tokens: Vec<Token> = Vec::with_capacity(source.len / 3);
    defer free(tokens.ptr);
    lex(a, source, 0, &tokens)?;
    let between = clock();
    let tree = parse(a, tokens[..])?;
    times[0][0] += between - start;
    times[0][1] += clock() - between;
    Ok(tree)
}

fn main() -> i64 {
    let mut a = Arena { .. };
    defer release(&a);
    let mut paths = args();
    let mut rounds = 0;
    if paths.len > 2 && paths[0] == "--time" { rounds = number_in(paths[1]); paths = paths[2..]; }
    let mut sources: Vec<[u8]> = Vec::new();
    defer { for s in sources { free(s.ptr); } free(sources.ptr); }
    for path in paths {
        match read_file(path) {
            Ok(s) => sources.push(s),
            Err(why) => { print("cannot read {}: {}", path, why); return 1; }
        }
    }
    if rounds > 0 {
        let mut best = [1e9; 2];
        for _ in 0..rounds {
            let mut times = [0.0; 2];
            let mut b = Arena { .. };
            for s in sources { let _ = read(&b, s, &times); }
            release(&b);
            for k in 0..2 { best[k] = min(best[k], times[k]); }
        }
        print("lexer {:.3} ms, parser {:.3} ms", best[0] * 1000.0, best[1] * 1000.0);
        return 0;
    }
    let mut out: Vec<u8> = Vec::new();
    defer free(out.ptr);
    let mut times = [0.0; 2];
    for s in sources, i in 0.. {
        out.format("file {}\n", paths[i]);
        match read(&a, s, &times) {
            Ok(p) => show(&out, p),
            Err(e) => out.format("error {}:{} {}\n", e.pos.line, e.pos.col, e.why),
        }
    }
    print(out[..]);
    0
}
