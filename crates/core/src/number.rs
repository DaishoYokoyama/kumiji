//! 照合に使う数の形。wasm の SIMD には16ビット整数の積和があるので整数、ほかでは `f32` が速い。

pub const LANES: usize = 8;

/// 隣り合う2つの成分を、[`place`] の並びで [`LANES`] 組入れたもの。
pub type Row = [Number; LANES * 2];

#[cfg(target_feature = "simd128")]
mod imp {
    use super::{LANES, Row};
    use std::arch::wasm32::*;

    pub type Number = i16;
    pub type Sum = i32;

    pub const fn place(lane: usize, half: usize) -> usize {
        lane * 2 + half
    }

    pub fn shrink(sum: Sum, bits: u32) -> Number {
        (sum >> bits) as i16
    }

    pub fn add_products(sums: &mut [Sum; LANES], row: &Row, pair: [Number; 2]) {
        let pair = i32x4_splat(pair[0] as u16 as i32 | (pair[1] as i32) << 16);
        let (rows, _) = row.as_chunks::<8>();
        for (sums, r) in sums.as_chunks_mut::<4>().0.iter_mut().zip(rows) {
            let row = i16x8(r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7]);
            let before = i32x4(sums[0], sums[1], sums[2], sums[3]);
            let sum = i32x4_add(before, i32x4_dot_i16x8(row, pair));
            *sums = [
                i32x4_extract_lane::<0>(sum),
                i32x4_extract_lane::<1>(sum),
                i32x4_extract_lane::<2>(sum),
                i32x4_extract_lane::<3>(sum),
            ];
        }
    }
}

#[cfg(not(target_feature = "simd128"))]
mod imp {
    use super::{LANES, Row};

    pub type Number = f32;
    pub type Sum = f32;

    pub const fn place(lane: usize, half: usize) -> usize {
        lane + half * LANES
    }

    pub fn shrink(sum: Sum, bits: u32) -> Number {
        sum / (1u32 << bits) as f32
    }

    pub fn add_products(sums: &mut [Sum; LANES], row: &Row, pair: [Number; 2]) {
        for (half, number) in row.as_chunks::<LANES>().0.iter().zip(pair) {
            for (sum, value) in sums.iter_mut().zip(half) {
                *sum += value * number;
            }
        }
    }
}

pub use imp::{Number, Sum, add_products, place, shrink};
