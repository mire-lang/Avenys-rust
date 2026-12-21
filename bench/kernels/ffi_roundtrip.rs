// F1: FFI roundtrip.
fn main() {
    let mut seed = std::hint::black_box(987654321i64);
    let mut i: i64 = 0;
    while i < 10_000_000 {
        seed = seed.abs();
        i += 1;
    }
    println!("{}", seed);
}
