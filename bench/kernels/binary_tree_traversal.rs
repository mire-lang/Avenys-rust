// B5: binary tree traversal.
fn main() {
    let mut seed = std::hint::black_box(987654321i64);
    // Build a linked list: each node links to the previous one
    // Node i points to node i-1 (or 0/null for the first node)
    let mut nxt: Vec<i64> = vec![0; 1_000_000];
    let mut prev: i64 = -1;
    let mut i: i64 = 0;
    while i < 1_000_000 {
        nxt[i as usize] = prev;
        prev = i;
        i += 1;
    }
    // Iterative traversal from the last node
    let mut total: i64 = 0;
    let mut idx: i64 = prev;
    while idx >= 0 {
        total += idx;
        idx = nxt[idx as usize];
    }
    println!("{}", total);
}
