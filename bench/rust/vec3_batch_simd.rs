// Explicit-SIMD Rust for vec3_batch: std::arch intrinsics, same op order as the scalar code.
// `sse` = 128-bit (same width koto emits), `avx` = 256-bit (needs AVX; upper bound reference).
use std::arch::x86_64::*;
use std::time::Instant;

macro_rules! kernel {
    ($name:ident, $feat:literal, $V:ty, $W:expr, $ld:ident, $st:ident, $set1:ident, $add:ident, $sub:ident, $mul:ident, $div:ident, $sqrt:ident) => {
        #[target_feature(enable = $feat)]
        unsafe fn $name(a: [&mut [f32]; 3], b: [&[f32]; 3], c: [&mut [f32]; 3], n: usize) {
            #[derive(Clone, Copy)] struct V3 { x: $V, y: $V, z: $V }
            #[inline(always)] unsafe fn add(a: V3, b: V3) -> V3 { V3 { x: $add(a.x, b.x), y: $add(a.y, b.y), z: $add(a.z, b.z) } }
            #[inline(always)] unsafe fn scale(a: V3, s: $V) -> V3 { V3 { x: $mul(a.x, s), y: $mul(a.y, s), z: $mul(a.z, s) } }
            #[inline(always)] unsafe fn dot(a: V3, b: V3) -> $V { $add($add($mul(a.x, b.x), $mul(a.y, b.y)), $mul(a.z, b.z)) }
            #[inline(always)] unsafe fn cross(a: V3, b: V3) -> V3 { V3 {
                x: $sub($mul(a.y, b.z), $mul(a.z, b.y)), y: $sub($mul(a.z, b.x), $mul(a.x, b.z)), z: $sub($mul(a.x, b.y), $mul(a.y, b.x)) } }
            #[inline(always)] unsafe fn normalize(a: V3) -> V3 { scale(a, $div($set1(1.0), $sqrt(dot(a, a)))) }
            let [ax, ay, az] = a; let [bx, by, bz] = b; let [cx, cy, cz] = c;
            let (k1, k2, k3) = ($set1(0.001), $set1(0.000001), $set1(0.999));
            let mut i = 0;
            while i < n {
                let la = |s: &[f32]| $ld(s.as_ptr().add(i));
                let av = V3 { x: la(ax), y: la(ay), z: la(az) };
                let bv = V3 { x: la(bx), y: la(by), z: la(bz) };
                let d = normalize(add(cross(av, bv), scale(av, k1)));
                let cv = add(V3 { x: la(cx), y: la(cy), z: la(cz) }, scale(d, $mul(dot(av, d), k2)));
                let na = add(scale(av, k3), d);
                $st(cx.as_mut_ptr().add(i), cv.x); $st(cy.as_mut_ptr().add(i), cv.y); $st(cz.as_mut_ptr().add(i), cv.z);
                $st(ax.as_mut_ptr().add(i), na.x); $st(ay.as_mut_ptr().add(i), na.y); $st(az.as_mut_ptr().add(i), na.z);
                i += $W;
            }
        }
    };
}
kernel!(pass_sse, "sse2", __m128, 4, _mm_loadu_ps, _mm_storeu_ps, _mm_set1_ps, _mm_add_ps, _mm_sub_ps, _mm_mul_ps, _mm_div_ps, _mm_sqrt_ps);
kernel!(pass_avx, "avx", __m256, 8, _mm256_loadu_ps, _mm256_storeu_ps, _mm256_set1_ps, _mm256_add_ps, _mm256_sub_ps, _mm256_mul_ps, _mm256_div_ps, _mm256_sqrt_ps);

fn main() {
    let avx = std::env::args().any(|a| a == "avx");
    let n = std::hint::black_box(262144usize);
    let mk = || vec![0f32; n];
    let (mut ax, mut ay, mut az, mut bx, mut by, mut bz, mut cx, mut cy, mut cz) = (mk(), mk(), mk(), mk(), mk(), mk(), mk(), mk(), mk());
    for i in 0..n {
        ax[i] = (i % 7) as f32 + 1.0; ay[i] = (i % 11) as f32 - 5.0; az[i] = (i % 13) as f32 * 0.5;
        bx[i] = (i % 5) as f32 - 2.0; by[i] = 1.0; bz[i] = (i % 3) as f32 + 0.25;
    }
    let t0 = Instant::now();
    for _ in 0..80 {
        let a = [&mut ax[..], &mut ay[..], &mut az[..]];
        let b = [&bx[..], &by[..], &bz[..]];
        let c = [&mut cx[..], &mut cy[..], &mut cz[..]];
        unsafe { if avx { pass_avx(a, b, c, n) } else { pass_sse(a, b, c, n) } }
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut sum = 0.0f64;
    for i in 0..n { sum += (cx[i] + cy[i] + cz[i]) as f64 + ax[i] as f64; }
    println!("{}", sum);
    println!("{}", ms);
}
