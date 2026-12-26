#[derive(Clone, Debug, PartialEq)]
pub struct SdfBitmap {
    pub width: u32,
    pub height: u32,
    pub spread: f32,
    pub data: Vec<u8>,
}

impl SdfBitmap {
    #[must_use]
    pub fn sample(&self, x: u32, y: u32) -> f32 {
        let i = ((y * self.width + x) * 4) as usize;
        f32::from(self.data[i]) / 255.0
    }

    #[must_use]
    pub fn signed_distance(&self, x: u32, y: u32) -> f32 {
        (0.5 - self.sample(x, y)) * 2.0 * self.spread
    }
}

#[derive(Clone, Debug, Default)]
struct Edt1dScratch {
    f: Vec<f32>,
    d: Vec<f32>,
    v: Vec<usize>,
    z: Vec<f32>,
    grid: Vec<f32>,
}

impl Edt1dScratch {
    fn squared_edt_into(
        &mut self,
        coverage: &[u8],
        width: usize,
        height: usize,
        seed_inside: bool,
        result: &mut Vec<f32>,
    ) {
        const INF: f32 = 1e20;
        let max_dim = width.max(height);
        let pixel_count = width * height;
        self.f.resize(height, 0.0);
        self.d.resize(height, 0.0);
        self.v.resize(max_dim, 0);
        self.z.resize(max_dim + 1, 0.0);
        self.grid.resize(pixel_count, 0.0);
        result.resize(pixel_count, 0.0);

        let f = &mut self.f[..height];
        let d = &mut self.d[..height];
        let v = &mut self.v[..max_dim];
        let z = &mut self.z[..=max_dim];
        let grid = &mut self.grid[..pixel_count];

        for x in 0..width {
            for y in 0..height {
                let is_inside = coverage[y * width + x] >= 128;
                f[y] = if is_inside == seed_inside { 0.0 } else { INF };
            }
            edt_1d(f, d, v, z);
            for y in 0..height {
                grid[y * width + x] = d[y];
            }
        }

        for y in 0..height {
            let row_start = y * width;
            let row_end = row_start + width;
            edt_1d(
                &grid[row_start..row_end],
                &mut result[row_start..row_end],
                v,
                z,
            );
        }
    }

    fn clear_and_shrink(&mut self) {
        self.f.clear();
        self.f.shrink_to_fit();
        self.d.clear();
        self.d.shrink_to_fit();
        self.v.clear();
        self.v.shrink_to_fit();
        self.z.clear();
        self.z.shrink_to_fit();
        self.grid.clear();
        self.grid.shrink_to_fit();
    }

    #[cfg(test)]
    fn total_capacity(&self) -> usize {
        self.f.capacity()
            + self.d.capacity()
            + self.v.capacity()
            + self.z.capacity()
            + self.grid.capacity()
    }
}

#[derive(Clone, Debug, Default)]
pub struct SdfScratch {
    edt: Edt1dScratch,
    dist_out: Vec<f32>,
    dist_in: Vec<f32>,
}

impl SdfScratch {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear_and_shrink(&mut self) {
        self.edt.clear_and_shrink();
        self.dist_out.clear();
        self.dist_out.shrink_to_fit();
        self.dist_in.clear();
        self.dist_in.shrink_to_fit();
    }

    #[cfg(test)]
    pub(crate) fn total_capacity(&self) -> usize {
        self.edt.total_capacity() + self.dist_out.capacity() + self.dist_in.capacity()
    }
}

fn edt_1d(f: &[f32], d: &mut [f32], v: &mut [usize], z: &mut [f32]) {
    const INF: f32 = 1e20;
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k = 0usize;
    v[0] = 0;
    z[0] = -INF;
    z[1] = INF;
    for q in 1..n {
        let fq = f[q] + (q * q) as f32;
        loop {
            let p = v[k];
            let fp = f[p] + (p * p) as f32;
            let s_intersect = (fq - fp) / (2.0 * q as f32 - 2.0 * p as f32);
            if s_intersect <= z[k] {
                if k == 0 {
                    v[0] = q;
                    z[0] = -INF;
                    z[1] = INF;
                    break;
                }
                k -= 1;
                continue;
            }
            k += 1;
            v[k] = q;
            z[k] = s_intersect;
            z[k + 1] = INF;
            break;
        }
    }
    let mut k = 0usize;
    for (q, out) in d.iter_mut().enumerate().take(n) {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let p = v[k];
        let dq = q as f32 - p as f32;
        *out = dq * dq + f[p];
    }
}

pub fn from_coverage_into(
    scratch: &mut SdfScratch,
    coverage: &[u8],
    width: u32,
    height: u32,
    spread: f32,
    out: &mut Vec<u8>,
) -> f32 {
    let w = width as usize;
    let h = height as usize;
    let pixel_count = w.checked_mul(h).expect("sdf bitmap dimensions overflow");
    assert!(coverage.len() >= pixel_count, "coverage bitmap too small");
    let spread = if spread.is_finite() {
        spread.clamp(0.5, 1024.0)
    } else {
        4.0
    };
    out.clear();
    if w == 0 || h == 0 {
        return spread;
    }

    let mut has_inside = false;
    let mut has_outside = false;
    for &cov in &coverage[..pixel_count] {
        if cov >= 128 {
            has_inside = true;
        } else {
            has_outside = true;
        }
        if has_inside && has_outside {
            break;
        }
    }

    let out_bytes = pixel_count
        .checked_mul(4)
        .expect("sdf output byte length overflow");
    out.resize(out_bytes, 0);

    if !has_inside || !has_outside {
        let v = if has_inside { 255u8 } else { 0u8 };
        for (i, &cov) in coverage.iter().enumerate().take(pixel_count) {
            let o = i * 4;
            out[o] = v;
            out[o + 1] = v;
            out[o + 2] = v;
            out[o + 3] = cov;
        }
        return spread;
    }

    scratch
        .edt
        .squared_edt_into(coverage, w, h, false, &mut scratch.dist_out);
    scratch
        .edt
        .squared_edt_into(coverage, w, h, true, &mut scratch.dist_in);

    let inv_two_spread = 1.0 / (2.0 * spread);
    for i in 0..pixel_count {
        let cov = coverage[i];
        let signed = if cov >= 128 {
            -scratch.dist_out[i].sqrt()
        } else {
            scratch.dist_in[i].sqrt()
        };
        let value = (0.5 - signed * inv_two_spread).clamp(0.0, 1.0);
        let v = (value * 255.0).round() as u8;
        let o = i * 4;
        out[o] = v;
        out[o + 1] = v;
        out[o + 2] = v;
        out[o + 3] = cov;
    }

    spread
}

#[must_use]
pub fn from_coverage_with_scratch(
    scratch: &mut SdfScratch,
    coverage: &[u8],
    width: u32,
    height: u32,
    spread: f32,
) -> SdfBitmap {
    let mut data = Vec::new();
    let spread = from_coverage_into(scratch, coverage, width, height, spread, &mut data);
    SdfBitmap {
        width,
        height,
        spread,
        data,
    }
}

#[must_use]
pub fn from_coverage(coverage: &[u8], width: u32, height: u32, spread: f32) -> SdfBitmap {
    let mut scratch = SdfScratch::new();
    from_coverage_with_scratch(&mut scratch, coverage, width, height, spread)
}

#[must_use]
pub fn reconstruct_coverage(field: &SdfBitmap, x: u32, y: u32, aa_width: f32) -> f32 {
    let v = field.sample(x, y);
    let w = (aa_width / (2.0 * field.spread)).max(1e-4);
    ((v - 0.5) / w + 0.5).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled_rect(w: u32, h: u32, x0: u32, y0: u32, x1: u32, y1: u32) -> Vec<u8> {
        let mut cov = vec![0u8; (w * h) as usize];
        for y in y0..y1 {
            for x in x0..x1 {
                cov[(y * w + x) as usize] = 255;
            }
        }
        cov
    }

    #[test]
    fn one_dimensional_transform_is_exact_for_two_seeds() {
        let f = [1e20, 0.0, 1e20, 1e20, 0.0, 1e20];
        let mut d = vec![0.0; 6];
        let mut v = vec![0usize; 6];
        let mut z = vec![0.0f32; 7];
        edt_1d(&f, &mut d, &mut v, &mut z);
        assert_eq!(d, vec![1.0, 0.0, 1.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn one_dimensional_transform_matches_brute_force() {
        let f = [1e20, 0.0, 1e20, 1e20, 0.0, 1e20];
        let mut d = vec![0.0; 6];
        let mut v = vec![0usize; 6];
        let mut z = vec![0.0f32; 7];
        edt_1d(&f, &mut d, &mut v, &mut z);
        let expected = [1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
        assert_eq!(d, expected);
    }

    #[test]
    fn transform_of_a_single_seed_is_quadratic_distance() {
        let f = [1e20, 1e20, 0.0, 1e20, 1e20];
        let mut d = vec![0.0; 5];
        let mut v = vec![0usize; 5];
        let mut z = vec![0.0f32; 6];
        edt_1d(&f, &mut d, &mut v, &mut z);
        assert_eq!(d, vec![4.0, 1.0, 0.0, 1.0, 4.0]);
    }

    #[test]
    fn field_is_half_at_the_boundary_and_signed_inside() {
        let cov = filled_rect(32, 32, 8, 8, 24, 24);
        let field = from_coverage(&cov, 32, 32, 8.0);
        let inside = field.signed_distance(8, 16);
        assert!(inside <= 0.0, "inside must be negative, got {inside}");
        let outside = field.signed_distance(6, 16);
        assert!(outside > 0.0, "outside must be positive, got {outside}");
        let centre = field.signed_distance(16, 16);
        assert!(centre < inside, "centre {centre} vs edge {inside}");
        assert!(centre <= -7.0, "centre distance {centre}");
    }

    #[test]
    fn coverage_reconstructs_the_original_shape() {
        let cov = filled_rect(24, 24, 6, 6, 18, 18);
        let field = from_coverage(&cov, 24, 24, 3.0);
        let mut mismatches = 0;
        for y in 0..24 {
            for x in 0..24 {
                let recon = reconstruct_coverage(&field, x, y, 1.0);
                let original = cov[(y * 24 + x) as usize] as f32 / 255.0;
                if (recon - original).abs() > 0.35 {
                    mismatches += 1;
                }
            }
        }
        assert!(
            mismatches <= 8,
            "{mismatches} texels disagree (of 576) — field is not faithful"
        );
    }

    #[test]
    fn empty_bitmap_produces_a_fully_outside_field() {
        let cov = vec![0u8; 16 * 16];
        let field = from_coverage(&cov, 16, 16, 4.0);
        for y in 0..16 {
            for x in 0..16 {
                assert!(
                    field.sample(x, y) <= 0.01,
                    "({x},{y}) = {}",
                    field.sample(x, y)
                );
            }
        }
    }

    #[test]
    fn fully_covered_bitmap_produces_a_fully_inside_field() {
        let cov = vec![255u8; 16 * 16];
        let field = from_coverage(&cov, 16, 16, 4.0);
        for y in 0..16 {
            for x in 0..16 {
                assert!(field.sample(x, y) >= 0.99);
            }
        }
    }

    #[test]
    fn the_encoding_is_high_inside_like_the_gpu() {
        let cov = filled_rect(16, 16, 4, 4, 12, 12);
        let field = from_coverage(&cov, 16, 16, 4.0);
        assert!(
            field.sample(8, 8) > 0.9,
            "the centre must read as inside, got {}",
            field.sample(8, 8)
        );
        assert!(
            field.sample(0, 0) < 0.1,
            "the corner must read as outside, got {}",
            field.sample(0, 0)
        );
        assert!(field.signed_distance(8, 8) < 0.0);
        assert!(field.signed_distance(0, 0) > 0.0);
    }

    #[test]
    fn field_saturates_at_the_spread_distance() {
        let cov = filled_rect(32, 32, 4, 4, 28, 28);
        let narrow = from_coverage(&cov, 32, 32, 2.0);
        assert!(
            (narrow.signed_distance(16, 16) + 2.0).abs() < 0.1,
            "must clamp at -spread, got {}",
            narrow.signed_distance(16, 16)
        );
    }

    #[test]
    fn spread_controls_the_gradient_width() {
        let cov = filled_rect(32, 32, 16, 0, 32, 32);
        let narrow = from_coverage(&cov, 32, 32, 2.0);
        let wide = from_coverage(&cov, 32, 32, 8.0);
        let a = narrow.sample(12, 16);
        let b = wide.sample(12, 16);
        assert!(b > a, "narrow {a} should decay faster than wide {b}");
    }

    #[test]
    fn output_is_rgba_and_alpha_preserves_coverage() {
        let cov = filled_rect(8, 8, 2, 2, 6, 6);
        let field = from_coverage(&cov, 8, 8, 2.0);
        assert_eq!(field.data.len(), 8 * 8 * 4);
        assert_eq!(field.data[(3 * 8 + 3) * 4 + 3], 255);
        assert_eq!(field.data[3], 0);
    }

    #[test]
    fn zero_sized_bitmap_is_handled() {
        let field = from_coverage(&[], 0, 0, 4.0);
        assert_eq!(field.width, 0);
        assert!(field.data.is_empty());
    }

    #[test]
    fn scratch_reuse_matches_fresh_computation_across_shapes_and_releases_capacity() {
        let cases: Vec<(u32, u32, Vec<u8>, f32)> = vec![
            (32, 32, filled_rect(32, 32, 6, 6, 26, 26), 4.0),
            (5, 29, filled_rect(5, 29, 1, 4, 4, 24), 3.0),
            (31, 7, filled_rect(31, 7, 3, 1, 27, 6), 5.0),
            (1, 1, vec![255u8], 4.0),
            (1, 1, vec![0u8], 4.0),
            (0, 12, Vec::new(), 4.0),
            (12, 0, Vec::new(), 4.0),
            (8, 8, vec![0u8; 64], 2.0),
            (8, 8, vec![255u8; 64], 2.0),
            (12, 10, filled_rect(12, 10, 2, 2, 9, 8), 0.1),
        ];

        let mut scratch = SdfScratch::new();
        let mut out = Vec::new();

        let warmup_cov = filled_rect(32, 32, 4, 4, 28, 28);
        from_coverage_into(&mut scratch, &warmup_cov, 32, 32, 4.0, &mut out);
        let warmed_f_ptr = scratch.edt.f.as_ptr();
        let warmed_v_ptr = scratch.edt.v.as_ptr();
        let warmed_z_ptr = scratch.edt.z.as_ptr();
        let warmed_out_ptr = out.as_ptr();
        let warmed_cap = scratch.total_capacity();
        assert!(warmed_cap > 0);

        for (w, h, cov, spread) in &cases {
            let expected = from_coverage(cov, *w, *h, *spread);
            let actual_spread = from_coverage_into(&mut scratch, cov, *w, *h, *spread, &mut out);
            assert_eq!(actual_spread, expected.spread);
            assert_eq!(out, expected.data, "mismatch for {w}x{h} spread={spread}");
        }

        assert_eq!(scratch.edt.f.as_ptr(), warmed_f_ptr);
        assert_eq!(scratch.edt.v.as_ptr(), warmed_v_ptr);
        assert_eq!(scratch.edt.z.as_ptr(), warmed_z_ptr);
        assert_eq!(out.as_ptr(), warmed_out_ptr);
        assert_eq!(scratch.total_capacity(), warmed_cap);

        scratch.clear_and_shrink();
        assert_eq!(scratch.total_capacity(), 0);
    }

    #[test]
    fn edt_1d_handles_empty_and_single_element() {
        let mut empty_d: [f32; 0] = [];
        let mut empty_v: [usize; 0] = [];
        let mut empty_z = [0.0f32; 1];
        edt_1d(&[], &mut empty_d, &mut empty_v, &mut empty_z);

        let mut single_d = [0.0f32; 1];
        let mut single_v = [0usize; 1];
        let mut single_z = [0.0f32; 2];
        edt_1d(&[3.5], &mut single_d, &mut single_v, &mut single_z);
        assert_eq!(single_d, [3.5]);
    }

    #[test]
    fn from_coverage_into_sanitizes_non_finite_spread() {
        let cov = [0u8, 255, 255, 0];
        let mut scratch = SdfScratch::default();
        let mut out = Vec::new();
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let effective = from_coverage_into(&mut scratch, &cov, 2, 2, bad, &mut out);
            assert_eq!(effective, 4.0);
            assert_eq!(out.len(), 16);
        }
        let clamped_hi = from_coverage_into(&mut scratch, &cov, 2, 2, 99_999.0, &mut out);
        assert_eq!(clamped_hi, 1024.0);
    }
}
