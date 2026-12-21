// B6: matrix multiply small.
fn main() {
    let mut seed = std::hint::black_box(987654321i64);
    let n = 100usize;
    let mut a = vec![0i64; n * n];
    let mut b = vec![0i64; n * n];
    let mut c = vec![0i64; n * n];
    let mut i = 0usize;
    while i < n {
        let mut j = 0usize;
        while j < n {
            a[i * n + j] = ((i as i64 + j as i64) % 97) as i64;
            b[i * n + j] = ((i as i64 * 2 + j as i64) % 97) as i64;
            j += 1;
        }
        i += 1;
    }
    let mut iter = 0i64;
    while iter < 1000 {
        let mut i = 0usize;
        while i < n {
            let mut j = 0usize;
            while j < n {
                let mut sum: i64 = 0;
                let mut k = 0usize;
                while k < n {
                    sum += a[i * n + k] * b[k * n + j];
                    k += 1;
                }
                c[i * n + j] = sum;
                j += 1;
            }
            i += 1;
        }
        iter += 1;
    }
    let mut acc: i64 = 0;
    let mut i = 0usize;
    while i < n {
        let mut j = 0usize;
        while j < n {
            acc = (acc + c[i * n + j]) % 1000003;
            j += 1;
        }
        i += 1;
    }
    println!("{}", acc);
}
