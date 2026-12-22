// A hash table from names to values of any type, for programs that say `use "names.k";` (count_names.k).
use "arena.k";

// `all` has the names in the order in which they are first seen. `slots` is searched from the
// place that the hash gives until the name or a 0 is found; its length is a power of two.
struct Entry<V> { key: [u8], hash: u64, value: V }
struct Map<V> {
    slots: [u32],           // index in `all` + 1, or 0
    all: Vec<Entry<V>>,
}

// 8 bytes at a time; the last piece may overlap the one before it
fn hash(s: [u8]) -> u64 {
    let k = 0x9E37_79B9_7F4A_7C15u64;
    let mut h = s.len as u64;
    if s.len >= 8 {
        let mut at = 0;
        while at + 8 < s.len {
            h = (h ^ (&s[at] as *u64)[0]) * k;
            h = h ^ (h >> 32);
            at += 8;
        }
        h = h ^ (&s[s.len - 8] as *u64)[0];
    } else if s.len >= 4 {
        h = h ^ ((&s[0] as *u32)[0] as u64) ^ (((&s[s.len - 4] as *u32)[0] as u64) << 32);
    } else if s.len > 0 {
        h = h ^ ((s[0] as u64) << 8) ^ ((s[s.len / 2] as u64) << 16) ^ ((s[s.len - 1] as u64) << 24);
    }
    h = h * k;
    h ^ (h >> 32)
}

// `defer release(&m);` after the `let` of a map: its memory is given back when the block ends.
// (Not that of the names: a map does not own them.)
fn release<V>(m: *Map<V>) {
    free(m.slots.ptr);
    free(m.all.ptr);
}

// twice as many slots; the entries stay where they are
fn grow<V>(m: *Map<V>) {
    let n = max(m.slots.len * 2, 64);
    free(m.slots.ptr);
    m.slots = alloc::<u32>(n)[0..n];
    for e in m.all, number in 1u32.. {
        let mut at = e.hash as i64 & (n - 1);
        while m.slots[at] != 0 { at = (at + 1) & (n - 1); }
        m.slots[at] = number;
    }
}

// The place in `slots` of a name, or of the 0 where it belongs. There must be a 0.
inline fn place_of<V>(m: *Map<V>, key: [u8], h: u64) -> i64 {
    let last = m.slots.len - 1;
    let mut at = h as i64 & last;
    while m.slots[at] != 0 {
        let k = m.slots[at] as i64 - 1;
        if m.all[k].hash == h && m.all[k].key == key { return at; }
        at = (at + 1) & last;
    }
    at
}

// The value of a name, if it is there. The pointer is good until the next `get_or_add`.
fn get<V>(m: *Map<V>, key: [u8]) -> Option<*V> {
    if m.slots.len == 0 { return None; }
    let slot = m.slots[place_of(m, key, hash(key))];
    if slot == 0 { None } else { Some(&m.all[slot as i64 - 1].value) }
}

// The value of a name; a new one gets `value`. The text of the name is not copied (`get_or_keep` does that).
fn get_or_add<V>(m: *Map<V>, key: [u8], value: V) -> *V {
    // at most 3/4 full, so there is always a 0 to find
    if m.all.len * 4 >= m.slots.len * 3 { grow(m); }
    let h = hash(key);
    let at = place_of(m, key, h);
    if m.slots[at] == 0 {
        m.all.push(Entry { key: key, hash: h, value: value });
        m.slots[at] = m.all.len as u32;
    }
    let k = m.slots[at] as i64 - 1;
    &m.all[k].value
}

// The same, for a name whose text does not stay: that of a new one is copied into the arena.
fn get_or_keep<V>(m: *Map<V>, texts: *Arena, key: [u8], value: V) -> *V {
    let n = m.all.len;
    let v = get_or_add(m, key, value);
    if m.all.len > n { m.all[n].key = keep(texts, key); }
    v
}
