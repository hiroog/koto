// The dicts of mame, the script language of mame.k: hash tables with strings, numbers and bools as keys.
// `all` has the pairs in the order in which they came. `slots` is searched from the place that the hash gives until the key or
// a 0 is found; its length is a power of two. The key of a pair that was removed is `Unset`, until the table is made anew.
use "names.k" as names;
use "mame_value.k";

fn can_be_key(v: Value) -> bool { match v { Value::Str(_) | Value::Num(_) | Value::Bool(_) => true, _ => false } }

fn hash_of(v: Value) -> u64 {
    match v {
        Value::Str(s) => {
            if s.hash == 0 { s.hash = max(names::hash(text_of(s)), 1); }
            s.hash
        }
        Value::Num(x) => {
            let y = x + 0.0;                    // (-0 is 0)
            let h = (&y as *u64)[0] * 0x9E37_79B9_7F4A_7C15;
            h ^ h >> 32
        }
        Value::Bool(b) => if b { 1 } else { 2 },
        _ => 0,
    }
}

// the place in `slots` of a key, or of the 0 where it belongs; there must be a 0
fn place_of(d: *Dict, key: Value, h: u64) -> i64 {
    let last = d.slots.len - 1;
    let mut at = h as i64 & last;
    while d.slots[at] != 0 {
        let p = &d.all[d.slots[at] as i64 - 1];
        if p.hash == h && equal(p.key, key) { return at; }
        at = (at + 1) & last;
    }
    at
}

// null: it is not there. The pointer is good until something is added.
fn dict_get(d: *Dict, key: Value) -> *Pair {
    if d.live == 0 { return null; }
    let k = d.slots[place_of(d, key, hash_of(key))];
    if k == 0 { null } else { &d.all[k as i64 - 1] }
}

fn dict_set(d: *Dict, key: Value, value: Value) {
    // at most 3/4 full, so there is always a 0 to find
    if d.all.len * 4 >= d.slots.len * 3 { make_room(d); }
    let h = hash_of(key);
    let at = place_of(d, key, h);
    if d.slots[at] != 0 { d.all[d.slots[at] as i64 - 1].value = value; return; }
    d.all.push(Pair { key: key, value: value, hash: h });
    d.slots[at] = d.all.len as u32;
    d.live += 1;
}

fn dict_remove(d: *Dict, key: Value) -> Value {
    let p = dict_get(d, key);
    if p == null { return Value::Nil; }
    let old = p.value;
    p[0] = Pair { key: Value::Unset, value: Value::Nil, hash: 0 };
    d.live -= 1;
    old
}

// Without the pairs that were removed, and with twice as many slots if that is not enough.
fn make_room(d: *Dict) {
    let mut n = max(d.slots.len, 8);
    if d.live * 2 >= n { n *= 2; }
    free(d.slots.ptr);
    d.slots = alloc::<u32>(n)[0..n];
    let mut k = 0;
    for p in d.all {
        if p.key == Value::Unset { continue; }
        let mut at = p.hash as i64 & (n - 1);
        while d.slots[at] != 0 { at = (at + 1) & (n - 1); }
        d.all[k] = p;
        k += 1;
        d.slots[at] = k as u32;
    }
    d.all.len = k;
}
