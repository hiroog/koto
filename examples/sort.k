// Sorting, for programs that say `use "sort.k";` (type_names.k, count_names.k).
//   inline fn by_name(a: Word, b: Word) -> bool { a.name < b.name }
//   sort(words[..], by_name);
// `less(a, b)`: does `a` belong before `b`? Where neither does, they stay in the order that they had.

fn sort<T>(v: [T], less: fn(T, T) -> bool) {
    if v.len <= 8 { merge_sort(v, v, less); return; }
    let other = alloc::<T>(v.len)[0..v.len];
    defer free(other.ptr);
    for x in v, mut y in other { y = x; }
    merge_sort(v, other, less);
}

// `other` has the same elements as `v`; what it has afterwards is of no use
fn merge_sort<T>(v: [T], other: [T], less: fn(T, T) -> bool) {
    if v.len <= 8 {
        for i in 1..v.len {
            let x = v[i];
            let mut at = i;
            while at > 0 && less(x, v[at - 1]) { v[at] = v[at - 1]; at -= 1; }
            v[at] = x;
        }
        return;
    }
    // sort the halves of `other`, and merge them into `v`
    let half = v.len / 2;
    merge_sort(other[..half], v[..half], less);
    merge_sort(other[half..], v[half..], less);
    let mut i = 0;
    let mut k = half;
    for mut x in v {
        if i < half && (k == other.len || !less(other[k], other[i])) { x = other[i]; i += 1; } else { x = other[k]; k += 1; }
    }
}

inline fn less<T>(a: T, b: T) -> bool { a < b }
inline fn greater<T>(a: T, b: T) -> bool { a > b }
