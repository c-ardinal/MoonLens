//! Word alignment from contextual embeddings (the SimAlign / awesome-align
//! family): two tokens are linked when each is likely to be the other's
//! match, measured by a softmax over the dot products in both
//! directions.

/// Probability both directions must reach. Measured on English ↔
/// Japanese with LaBSE layer 8 (see the phrase-alignment development record).
pub const THRESHOLD: f32 = 1e-3;

/// Links `(i, j)` between the `n` rows of `a` and the `m` rows of `b`
/// (row-major, `dim` columns each).
pub fn mutual_softmax(
    a: &[f32],
    n: usize,
    b: &[f32],
    m: usize,
    dim: usize,
    threshold: f32,
) -> Vec<(usize, usize)> {
    if n == 0 || m == 0 {
        return Vec::new();
    }
    let mut sim = vec![0f32; n * m];
    for i in 0..n {
        let ra = &a[i * dim..(i + 1) * dim];
        for j in 0..m {
            let rb = &b[j * dim..(j + 1) * dim];
            sim[i * m + j] = ra.iter().zip(rb).map(|(x, y)| x * y).sum();
        }
    }
    // Row-wise (a → b) softmax.
    let mut fwd = sim.clone();
    for i in 0..n {
        softmax(&mut fwd[i * m..(i + 1) * m]);
    }
    // Column-wise (b → a) softmax.
    let mut bwd = vec![0f32; n * m];
    let mut col = vec![0f32; n];
    for j in 0..m {
        for i in 0..n {
            col[i] = sim[i * m + j];
        }
        softmax(&mut col);
        for i in 0..n {
            bwd[i * m + j] = col[i];
        }
    }
    let mut out = Vec::new();
    for i in 0..n {
        for j in 0..m {
            if fwd[i * m + j] > threshold && bwd[i * m + j] > threshold {
                out.push((i, j));
            }
        }
    }
    out
}

fn softmax(v: &mut [f32]) {
    let max = v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for x in v.iter_mut() {
        *x = (*x - max).exp();
        sum += *x;
    }
    for x in v.iter_mut() {
        *x /= sum;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_rows_that_match_each_other() {
        // a0 ≈ b1, a1 ≈ b0, a2 matches nothing well in either direction.
        let a = [10.0, 0.0, 0.0, 10.0, -5.0, -5.0];
        let b = [0.0, 10.0, 10.0, 0.0];
        let links = mutual_softmax(&a, 3, &b, 2, 2, THRESHOLD);
        assert_eq!(links, [(0, 1), (1, 0)]);
    }

    #[test]
    fn a_shared_match_links_both_rows() {
        // Two source tokens with the same meaning both point at b0.
        let a = [10.0, 0.0, 10.0, 0.0];
        let b = [10.0, 0.0, 0.0, -10.0];
        let links = mutual_softmax(&a, 2, &b, 2, 2, THRESHOLD);
        assert_eq!(links, [(0, 0), (1, 0)]);
    }

    #[test]
    fn empty_sides_have_no_links() {
        assert!(mutual_softmax(&[], 0, &[1.0], 1, 1, THRESHOLD).is_empty());
    }
}
