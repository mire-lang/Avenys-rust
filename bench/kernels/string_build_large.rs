// C3: string build large.
fn main() {
    let mut seed = std::hint::black_box(987654321i64);
    let mut s = String::new();
    let mut i: i64 = 0;
    while i < 100000 {
        s.push_str(&format!("x{}", i % 10));
        i += 1;
    }
    seed = (seed + s.len() as i64) % 1_000_003;
    println!("{}", seed);
}
