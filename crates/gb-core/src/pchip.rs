//! Monotone piecewise cubic Hermite interpolation (Fritsch–Carlson).

fn slopes(x: &[f64], y: &[f64]) -> Vec<f64> {
    let n = x.len();
    let h: Vec<f64> = (0..n - 1).map(|i| x[i + 1] - x[i]).collect();
    let delta: Vec<f64> = (0..n - 1).map(|i| (y[i + 1] - y[i]) / h[i]).collect();
    let mut d = vec![0.0; n];
    if n == 2 {
        d[0] = delta[0];
        d[1] = delta[0];
        return d;
    }
    for i in 1..n - 1 {
        if delta[i - 1] * delta[i] <= 0.0 {
            d[i] = 0.0;
        } else {
            let w1 = 2.0 * h[i] + h[i - 1];
            let w2 = h[i] + 2.0 * h[i - 1];
            d[i] = (w1 + w2) / (w1 / delta[i - 1] + w2 / delta[i]);
        }
    }
    let sg = crate::math::sgn;
    let end = |h0: f64, h1: f64, m0: f64, m1: f64| {
        let mut v = ((2.0 * h0 + h1) * m0 - h0 * m1) / (h0 + h1);
        if sg(v) != sg(m0) {
            v = 0.0;
        } else if sg(m0) != sg(m1) && v.abs() > (3.0 * m0).abs() {
            v = 3.0 * m0;
        }
        v
    };
    d[0] = end(h[0], h[1], delta[0], delta[1]);
    d[n - 1] = end(h[n - 2], h[n - 3], delta[n - 2], delta[n - 3]);
    d
}

/// Interpolator over strictly increasing knots; clamps outside the range.
#[derive(Clone, Debug)]
pub struct Pchip {
    x: Vec<f64>,
    cols: Vec<Vec<f64>>,
    ds: Vec<Vec<f64>>,
}

impl Pchip {
    /// `rows[i]` holds the column values at knot `xs[i]`.
    pub fn new(xs: &[f64], rows: &[Vec<f64>]) -> Self {
        let ncol = rows[0].len();
        let cols: Vec<Vec<f64>> = (0..ncol).map(|c| rows.iter().map(|r| r[c]).collect()).collect();
        let ds = cols.iter().map(|y| slopes(xs, y)).collect();
        Pchip { x: xs.to_vec(), cols, ds }
    }
    pub fn scalar(xs: &[f64], ys: &[f64]) -> Self {
        Pchip { x: xs.to_vec(), cols: vec![ys.to_vec()], ds: vec![slopes(xs, ys)] }
    }
    pub fn domain(&self) -> (f64, f64) { (self.x[0], *self.x.last().unwrap()) }
    pub fn ncols(&self) -> usize { self.cols.len() }

    fn locate(&self, t: f64) -> usize {
        let n = self.x.len();
        let (mut lo, mut hi) = (0usize, n - 2);
        while lo < hi {
            let mid = (lo + hi + 1) >> 1;
            if self.x[mid] <= t { lo = mid } else { hi = mid - 1 }
        }
        lo
    }

    fn seg(&self, t: f64) -> (usize, f64, f64) {
        let n = self.x.len();
        let mut t = t;
        if t <= self.x[0] { t = self.x[0]; }
        if t >= self.x[n - 1] { t = self.x[n - 1]; }
        let i = self.locate(t);
        let h = self.x[i + 1] - self.x[i];
        (i, (t - self.x[i]) / h, h)
    }

    #[inline]
    fn one(&self, c: usize, i: usize, s: f64, h: f64) -> f64 {
        let y = &self.cols[c];
        let d = &self.ds[c];
        let s2 = s * s;
        let s3 = s2 * s;
        (2.0 * s3 - 3.0 * s2 + 1.0) * y[i] + (s3 - 2.0 * s2 + s) * h * d[i]
            + (-2.0 * s3 + 3.0 * s2) * y[i + 1] + (s3 - s2) * h * d[i + 1]
    }

    pub fn eval(&self, t: f64) -> Vec<f64> {
        let (i, s, h) = self.seg(t);
        (0..self.cols.len()).map(|c| self.one(c, i, s, h)).collect()
    }
    pub fn eval_into(&self, t: f64, out: &mut [f64]) {
        let (i, s, h) = self.seg(t);
        for (c, o) in out.iter_mut().enumerate() { *o = self.one(c, i, s, h); }
    }
    pub fn eval1(&self, t: f64) -> f64 {
        let (i, s, h) = self.seg(t);
        self.one(0, i, s, h)
    }
}

pub fn linspace(a: f64, b: f64, n: usize) -> Vec<f64> {
    if n == 1 { return vec![a]; }
    (0..n).map(|i| a + ((b - a) * i as f64) / (n - 1) as f64).collect()
}
