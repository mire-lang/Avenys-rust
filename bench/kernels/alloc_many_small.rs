// A11: many small allocations.
use std::hint::black_box;
fn main() {
    let mut seed = black_box(987654321i64);
    let mut i: i64 = 0;
    while i < 1_000_000 {
        let sz = (seed + i) % 48 + 16;
        let _p = vec![0i8; sz as usize];
        seed = (seed + sz) % 1_000_003;
        i += 1;
    }
    println!("{}", seed);
}
