// A hash table from names to numbers, for programs that say `use "names.k";` (count_names.k).

// The names are numbered in the order in which they are first seen, so what belongs to a
// name can be in any array with that index. `slots` is searched from the place that the
// hash gives until the name or a 0 is found; its length is a power of two.
struct Name { text: [u8], hash: u64 }
struct Names {
    slots: [u32],           // number + 1, or 0
    all: Vec<Name>,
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

// twice as many slots; the names stay where they are
fn grow(m: *Names) {
    let n = max(m.slots.len * 2, 64);
    free(m.slots.ptr);
    m.slots = alloc::<u32>(n)[0..n];
    for name in m.all, number in 1u32.. {
        let mut at = name.hash as i64 & (n - 1);
        while m.slots[at] != 0 { at = (at + 1) & (n - 1); }
        m.slots[at] = number;
    }
}

// The place in `slots` of a name, or of the 0 where it belongs. There must be a 0.
inline fn place_of(m: *Names, text: [u8], h: u64) -> i64 {
    let last = m.slots.len - 1;
    let mut at = h as i64 & last;
    while m.slots[at] != 0 {
        let k = m.slots[at] as i64 - 1;
        if m.all[k].hash == h && m.all[k].text == text { return at; }
        at = (at + 1) & last;
    }
    at
}

// The number of a name, if it is there.
fn find(m: *Names, text: [u8]) -> Option<i64> {
    if m.slots.len == 0 { return None; }
    let slot = m.slots[place_of(m, text, hash(text))];
    if slot == 0 { None } else { Some(slot as i64 - 1) }
}

// The number of a name; a new one gets the next number. The text is not copied.
fn number_of(m: *Names, text: [u8]) -> i64 {
    // at most 3/4 full, so there is always a 0 to find
    if m.all.len * 4 >= m.slots.len * 3 { grow(m); }
    let h = hash(text);
    let at = place_of(m, text, h);
    if m.slots[at] != 0 { return m.slots[at] as i64 - 1; }
    m.all.push(Name { text: text, hash: h });
    m.slots[at] = m.all.len as u32;
    m.all.len - 1
}
