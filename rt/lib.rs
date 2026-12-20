// Root of the static library linked into koto executables (see koto_rt.rs).
#![no_std]

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

include!("koto_rt.rs");
