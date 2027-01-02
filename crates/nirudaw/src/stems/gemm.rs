//! The matrix product under STEM SPLIT's convolutions: `C = A * B (+ C)`,
//! row-major f32, spread over a few threads. With AVX2 and FMA (checked
//! at run time) a 6 x 16 register tile in intrinsics over tiles of K that
//! stay in the cache; elsewhere, and for the edges, plain loops the
//! compiler vectorizes.
//!
//! Offline work only: it allocates, spawns threads and never touches the
//! audio thread.

/// K per tile (the B tile stays in L2).
const KC: usize = 256;

/// `a[m x k]` and `b[k x n]`, row-major with row strides `lda`, `ldb`.
pub struct Mat<'a> {
    pub a: &'a [f32],
    pub lda: usize,
    pub b: &'a [f32],
    pub ldb: usize,
}

/// One thread's share: rows `c` (their count is `c.len() / ldc`), `c +=
/// a * b` (with `add` false C is overwritten).
pub fn gemm_rows(m: &Mat, k: usize, n: usize, c: &mut [f32], ldc: usize, add: bool) {
    let rows = c.len().checked_div(ldc).unwrap_or(0);
    if rows == 0 || n == 0 {
        return;
    }
    if !add {
        for r in 0..rows {
            c[r * ldc..r * ldc + n].fill(0.0);
        }
    }
    if k == 0 {
        return;
    }
    assert!(m.a.len() >= (rows - 1) * m.lda + k, "A is too short");
    assert!(m.b.len() >= (k - 1) * m.ldb + n, "B is too short");
    assert!(ldc >= n && m.ldb >= n && m.lda >= k);
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma") {
            // SAFETY: the CPU has AVX2 and FMA; the sizes were checked.
            unsafe { fma::gemm(m, k, n, c, ldc, rows) };
            return;
        }
    }
    plain(m, (0, rows), (0, n), (0, k), c, ldc);
}

/// `c[rows][cols] += a[rows][ks] * b[ks][cols]` by plain loops (the
/// compiler vectorizes the columns).
fn plain(
    m: &Mat,
    rows: (usize, usize),
    cols: (usize, usize),
    ks: (usize, usize),
    c: &mut [f32],
    ldc: usize,
) {
    let (a, lda, b, ldb) = (m.a, m.lda, m.b, m.ldb);
    if cols.1 - cols.0 == 1 {
        // A matrix times a vector: dot products, eight lanes.
        let j = cols.0;
        for r in rows.0..rows.1 {
            let mut lanes = [0f32; 8];
            let mut kk = ks.0;
            while kk + 8 <= ks.1 {
                for (l, v) in lanes.iter_mut().enumerate() {
                    *v += a[r * lda + kk + l] * b[(kk + l) * ldb + j];
                }
                kk += 8;
            }
            let mut s: f32 = lanes.iter().sum();
            while kk < ks.1 {
                s += a[r * lda + kk] * b[kk * ldb + j];
                kk += 1;
            }
            c[r * ldc + j] += s;
        }
        return;
    }
    for r in rows.0..rows.1 {
        let cr = &mut c[r * ldc + cols.0..r * ldc + cols.1];
        for kk in ks.0..ks.1 {
            let av = a[r * lda + kk];
            let br = &b[kk * ldb + cols.0..kk * ldb + cols.1];
            for (x, bv) in cr.iter_mut().zip(br) {
                *x += av * *bv;
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod fma {
    use super::{plain, Mat, KC};
    use std::arch::x86_64::*;

    const MR: usize = 6;
    const NR: usize = 16;

    /// # Safety
    /// AVX2 and FMA; the slices hold the sizes (`gemm_rows` checks).
    #[target_feature(enable = "avx2,fma")]
    pub unsafe fn gemm(m: &Mat, k: usize, n: usize, c: &mut [f32], ldc: usize, rows: usize) {
        let full_n = n / NR * NR;
        let mut k0 = 0;
        while k0 < k {
            let kc = KC.min(k - k0);
            let mut r0 = 0;
            while r0 < rows {
                let mr = MR.min(rows - r0);
                let mut j0 = 0;
                while j0 < full_n {
                    let (a, b, cp) = (
                        m.a.as_ptr().add(r0 * m.lda + k0),
                        m.b.as_ptr().add(k0 * m.ldb + j0),
                        c.as_mut_ptr().add(r0 * ldc + j0),
                    );
                    match mr {
                        6 => tile::<6>(a, m.lda, b, m.ldb, kc, cp, ldc),
                        5 => tile::<5>(a, m.lda, b, m.ldb, kc, cp, ldc),
                        4 => tile::<4>(a, m.lda, b, m.ldb, kc, cp, ldc),
                        3 => tile::<3>(a, m.lda, b, m.ldb, kc, cp, ldc),
                        2 => tile::<2>(a, m.lda, b, m.ldb, kc, cp, ldc),
                        _ => tile::<1>(a, m.lda, b, m.ldb, kc, cp, ldc),
                    }
                    j0 += NR;
                }
                r0 += MR;
            }
            // The columns past the tiles (a single column: dot products).
            if full_n < n {
                plain(m, (0, rows), (full_n, n), (k0, k0 + kc), c, ldc);
            }
            k0 += kc;
        }
    }

    /// C[R][16] += A[R][kc] * B[kc][16] (R up to 6).
    #[target_feature(enable = "avx2,fma")]
    #[inline]
    unsafe fn tile<const R: usize>(
        a: *const f32,
        lda: usize,
        b: *const f32,
        ldb: usize,
        kc: usize,
        c: *mut f32,
        ldc: usize,
    ) {
        let mut acc = [_mm256_setzero_ps(); 2 * MR];
        for kk in 0..kc {
            let b0 = _mm256_loadu_ps(b.add(kk * ldb));
            let b1 = _mm256_loadu_ps(b.add(kk * ldb + 8));
            for r in 0..R {
                let av = _mm256_broadcast_ss(&*a.add(r * lda + kk));
                acc[2 * r] = _mm256_fmadd_ps(av, b0, acc[2 * r]);
                acc[2 * r + 1] = _mm256_fmadd_ps(av, b1, acc[2 * r + 1]);
            }
        }
        for r in 0..R {
            let p = c.add(r * ldc);
            _mm256_storeu_ps(p, _mm256_add_ps(_mm256_loadu_ps(p), acc[2 * r]));
            _mm256_storeu_ps(
                p.add(8),
                _mm256_add_ps(_mm256_loadu_ps(p.add(8)), acc[2 * r + 1]),
            );
        }
    }
}

/// `c[m x n] = a * b` with rows spread over `threads` (the caller's
/// threads work at the caller's priority: `stems::worker` runs niced).
pub fn gemm(m: &Mat, k: usize, n: usize, c: &mut [f32], threads: usize) {
    let rows = c.len() / n.max(1);
    let t = threads.clamp(1, 16).min(rows.div_ceil(24)).max(1);
    if t == 1 {
        gemm_rows(m, k, n, c, n, false);
        return;
    }
    let per = rows.div_ceil(t).div_ceil(6) * 6;
    std::thread::scope(|s| {
        for (i, part) in c.chunks_mut(per * n).enumerate() {
            let sub = Mat {
                a: &m.a[i * per * m.lda..],
                lda: m.lda,
                b: m.b,
                ldb: m.ldb,
            };
            s.spawn(move || {
                super::worker::lower_priority();
                gemm_rows(&sub, k, n, part, n, false)
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive(a: &[f32], b: &[f32], m: usize, k: usize, n: usize) -> Vec<f32> {
        let mut c = vec![0f32; m * n];
        for i in 0..m {
            for j in 0..n {
                let mut s = 0f64;
                for l in 0..k {
                    s += a[i * k + l] as f64 * b[l * n + j] as f64;
                }
                c[i * n + j] = s as f32;
            }
        }
        c
    }

    #[test]
    fn the_product_matches_the_plain_sum_for_odd_sizes() {
        for &(m, k, n) in &[
            (1, 1, 1),
            (5, 7, 3),
            (37, 300, 19),
            (64, 513, 48),
            (9, 50, 16),
            (13, 600, 1),
            (12, 40, 32),
        ] {
            let a: Vec<f32> = (0..m * k)
                .map(|i| ((i * 37 % 101) as f32 - 50.0) / 50.0)
                .collect();
            let b: Vec<f32> = (0..k * n)
                .map(|i| ((i * 53 % 97) as f32 - 48.0) / 48.0)
                .collect();
            let want = naive(&a, &b, m, k, n);
            for threads in [1, 3] {
                let mut c = vec![7f32; m * n];
                gemm(
                    &Mat {
                        a: &a,
                        lda: k,
                        b: &b,
                        ldb: n,
                    },
                    k,
                    n,
                    &mut c,
                    threads,
                );
                for (x, y) in c.iter().zip(&want) {
                    assert!(
                        (x - y).abs() < 1e-3 * (1.0 + y.abs()),
                        "{m}x{k}x{n}: {x} {y}"
                    );
                }
            }
        }
        // The plain path alone (the one CPUs without AVX2 take).
        let (m, k, n) = (10, 70, 20);
        let a: Vec<f32> = (0..m * k).map(|i| (i % 7) as f32 - 3.0).collect();
        let b: Vec<f32> = (0..k * n).map(|i| (i % 5) as f32 - 2.0).collect();
        let mut c = vec![0f32; m * n];
        plain(
            &Mat {
                a: &a,
                lda: k,
                b: &b,
                ldb: n,
            },
            (0, m),
            (0, n),
            (0, k),
            &mut c,
            n,
        );
        assert_eq!(c, naive(&a, &b, m, k, n));
    }
}
