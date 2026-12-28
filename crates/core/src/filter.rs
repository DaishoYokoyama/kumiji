/// Upper limit on the radius of [`gaussian`].
const MAX_RADIUS: usize = 6;

/// Weights for one side. `[0]` is the center, and both sides together sum to 1.
pub fn gaussian(sigma: f32) -> Vec<f32> {
    let radius = (sigma * 2.5).ceil() as usize;
    let mut half: Vec<f32> =
        (0..=radius).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let total = half[0] + 2.0 * half[1..].iter().sum::<f32>();
    half.iter_mut().for_each(|weight| *weight /= total);
    half
}

/// Unlike `f32::max`, this becomes a SIMD instruction on wasm too.
pub fn larger(a: f32, b: f32) -> f32 {
    if b > a { b } else { a }
}

pub fn add_scaled(out: &mut [f32], input: &[f32], weight: f32) {
    for (out, input) in out.iter_mut().zip(input) {
        *out += input * weight;
    }
}

fn convolve(center: &[f32], pairs: &[(&[f32], &[f32])], kernel: &[f32], out: &mut [f32]) {
    const LANES: usize = 16;
    let (blocks, tail) = out.as_chunks_mut::<LANES>();
    let done = blocks.len() * LANES;
    for (i, out) in blocks.iter_mut().enumerate() {
        let at = |line: &[f32]| *line[i * LANES..].first_chunk::<LANES>().unwrap();
        let mut sum = at(center).map(|value| value * kernel[0]);
        for (&(a, b), weight) in pairs.iter().zip(&kernel[1..]) {
            let (a, b) = (at(a), at(b));
            for lane in 0..LANES {
                sum[lane] += (a[lane] + b[lane]) * weight;
            }
        }
        *out = sum;
    }
    for (x, out) in (done..).zip(tail) {
        *out = center[x] * kernel[0];
        for ((a, b), weight) in pairs.iter().zip(&kernel[1..]) {
            *out += (a[x] + b[x]) * weight;
        }
    }
}

/// Blurs vertically and horizontally. If `edge` is true, edge pixels are extended outward. If
/// false, everything outside is treated as 0.
pub fn blur(input: &[f32], width: usize, kernel: &[f32], edge: bool, out: &mut Vec<f32>) {
    let height = input.len() / width;
    let radius = kernel.len() - 1;
    let row = |y: usize| &input[y * width..][..width];
    let blank = vec![0.0; width];
    let mut line = vec![0.0; width + 2 * radius];
    out.resize(input.len(), 0.0);
    for (y, out) in out.chunks_exact_mut(width).enumerate() {
        let outside = |nearest| if edge { row(nearest) } else { &blank[..] };
        let pairs: [_; MAX_RADIUS] = std::array::from_fn(|i| {
            let above = y.checked_sub(i + 1).map_or_else(|| outside(0), row);
            let below = y + i + 1;
            (above, if below < height { row(below) } else { outside(height - 1) })
        });
        convolve(row(y), &pairs[..radius], kernel, &mut line[radius..][..width]);
        if edge {
            let (first, last) = (line[radius], line[radius + width - 1]);
            line[..radius].fill(first);
            line[radius + width..].fill(last);
        }
        let pairs: [_; MAX_RADIUS] = std::array::from_fn(|i| {
            let distance = (i + 1).min(radius);
            (&line[radius - distance..], &line[radius + distance..])
        });
        convolve(&line[radius..], &pairs[..radius], kernel, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_matches_the_plain_sum_up_to_the_edges() {
        let kernel = gaussian(2.4);
        let radius = kernel.len() as isize - 1;
        for (width, height) in [(1, 1), (3, 9), (16, 2), (37, 11)] {
            let picture: Vec<f32> = (0..width * height).map(|i| (i * i % 97) as f32).collect();
            for edge in [true, false] {
                let pixel = |x: isize, y: isize| {
                    let (w, h) = (width as isize, height as isize);
                    let inside = (0..w).contains(&x) && (0..h).contains(&y);
                    let near = y.clamp(0, h - 1) * w + x.clamp(0, w - 1);
                    if inside || edge { picture[near as usize] } else { 0.0 }
                };
                let mut blurred = Vec::new();
                blur(&picture, width, &kernel, edge, &mut blurred);
                for (i, value) in blurred.iter().enumerate() {
                    let (x, y) = ((i % width) as isize, (i / width) as isize);
                    let mut sum = 0.0;
                    for dy in -radius..=radius {
                        for dx in -radius..=radius {
                            let weight = kernel[dx.unsigned_abs()] * kernel[dy.unsigned_abs()];
                            sum += pixel(x + dx, y + dy) * weight;
                        }
                    }
                    assert!(
                        (value - sum).abs() < 1e-3,
                        "{width}x{height} {edge} {i}: {value} {sum}"
                    );
                }
            }
        }
    }
}
