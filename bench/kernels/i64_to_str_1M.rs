// A10: integer-to-text round trip, 1M iterations.
fn main() {
    let mut seed = std::hint::black_box(987654321i64);
    let mut i: i64 = 0;
    while i < 1_000_000 {
        let n = (seed + i) % 1_000_000;
        let s = n.to_string();
        let back: i64 = s.parse().unwrap();
        seed = (seed + back + s.len() as i64) % 1_000_003;
        i += 1;
    }
    println!("{}", seed);
}
