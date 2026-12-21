// C2: string concat chain.
fn main() {
    let mut seed = std::hint::black_box(987654321i64);
    let mut i: i64 = 0;
    while i < 1_000_000 {
        let mut s = String::new();
        let mut j: i64 = 0;
        while j < 10 {
            s.push_str(&format!("part{}", j));
            j += 1;
        }
        seed = (seed + s.len() as i64) % 1_000_003;
        i += 1;
    }
    println!("{}", seed);
}
