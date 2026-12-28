//! Number types used for matching. wasm SIMD has a multiply-add for 16-bit integers, so integers
//! are used there. Elsewhere `f32` is faster.

pub const LANES: usize = 8;

/// One value for each of 4 glyphs.
pub type Group = [Sum; LANES / 2];

/// One picture column, or one value for each of 8 glyphs.
pub type Column = [Number; LANES];

/// [`LANES`] pairs of adjacent components, laid out in [`place`] order.
pub type Row = [Number; LANES * 2];

#[cfg(target_feature = "simd128")]
mod imp {
    use super::{Column, Group, LANES, Row};
    use std::arch::wasm32::*;

    pub type Number = i16;
    pub type Sum = i32;

    pub fn whole(value: f32) -> Sum {
        value.round() as Sum
    }

    /// The point `part / parts` of the way from `a` to `b`.
    pub fn blend<const N: usize>(
        a: &[Number; N],
        b: &[Number; N],
        part: usize,
        parts: usize,
    ) -> [Number; N] {
        const BITS: u32 = 14;
        let far = ((part << BITS) / parts) as Sum;
        let near = (1 << BITS) - far;
        std::array::from_fn(|i| shrink(a[i] as Sum * near + b[i] as Sum * far, BITS))
    }

    pub const fn place(lane: usize, half: usize) -> usize {
        lane * 2 + half
    }

    fn load([a, b, c, d, e, f, g, h]: Column) -> v128 {
        i16x8(a, b, c, d, e, f, g, h)
    }

    fn floats([a, b, c, d]: [f32; 4]) -> v128 {
        f32x4(a, b, c, d)
    }

    fn column(value: v128) -> Column {
        [
            i16x8_extract_lane::<0>(value),
            i16x8_extract_lane::<1>(value),
            i16x8_extract_lane::<2>(value),
            i16x8_extract_lane::<3>(value),
            i16x8_extract_lane::<4>(value),
            i16x8_extract_lane::<5>(value),
            i16x8_extract_lane::<6>(value),
            i16x8_extract_lane::<7>(value),
        ]
    }

    pub fn round(values: &[f32; LANES], scale: f32) -> Column {
        let scale = f32x4_splat(scale);
        let [low, high] = [0, 4].map(|start| {
            let values = [0, 1, 2, 3].map(|lane| values[start + lane]);
            i32x4_trunc_sat_f32x4(f32x4_mul(floats(values), scale))
        });
        column(i16x8_narrow_i32x4(low, high))
    }

    pub fn transpose(rows: &[Column; LANES]) -> [Column; LANES] {
        let [a, b, c, d, e, f, g, h] = rows.map(load);
        let pair = |a, b| {
            let low = i16x8_shuffle::<0, 8, 1, 9, 2, 10, 3, 11>(a, b);
            (low, i16x8_shuffle::<4, 12, 5, 13, 6, 14, 7, 15>(a, b))
        };
        let [(ae0, ae1), (bf0, bf1), (cg0, cg1), (dh0, dh1)] =
            [pair(a, e), pair(b, f), pair(c, g), pair(d, h)];
        let [(p0, p1), (p2, p3), (q0, q1), (q2, q3)] =
            [pair(ae0, cg0), pair(ae1, cg1), pair(bf0, dh0), pair(bf1, dh1)];
        let [(r0, r1), (r2, r3), (r4, r5), (r6, r7)] =
            [pair(p0, q0), pair(p1, q1), pair(p2, q2), pair(p3, q3)];
        [r0, r1, r2, r3, r4, r5, r6, r7].map(column)
    }

    /// Whether the largest component difference exceeds `limit`.
    pub fn apart(a: &Column, b: &Column, limit: f32) -> bool {
        let gap = i16x8_abs(i16x8_sub_sat(load(*a), load(*b)));
        v128_any_true(i16x8_gt(gap, i16x8_splat(limit as i16)))
    }

    /// Sum of squares. Assumes the norm of the column fits in an `i16`.
    pub fn energy(values: &Column) -> f32 {
        let squares = i32x4_dot_i16x8(load(*values), load(*values));
        let pairs = i32x4_add(squares, i32x4_shuffle::<2, 3, 0, 1>(squares, squares));
        (i32x4_extract_lane::<0>(pairs) + i32x4_extract_lane::<1>(pairs)) as f32
    }

    pub fn shrink(sum: Sum, bits: u32) -> Number {
        (sum >> bits) as i16
    }

    pub fn real(sum: Sum) -> f32 {
        sum as f32
    }

    fn group([a, b, c, d]: Group) -> v128 {
        i32x4(a, b, c, d)
    }

    // Without intrinsics, these loops turn into shuffles between groups.
    fn most(groups: impl Iterator<Item = v128>) -> Sum {
        let most = groups.fold(i32x4_splat(Sum::MIN), |most, group| i32x4_max(most, group));
        let most = i32x4_max(most, i32x4_shuffle::<2, 3, 0, 1>(most, most));
        i32x4_extract_lane::<0>(most).max(i32x4_extract_lane::<1>(most))
    }

    pub fn highest(groups: &[Group]) -> Sum {
        most(groups.iter().map(|values| group(*values)))
    }

    /// Same as [`highest`] of the weighted sums of `a` and `b`.
    pub fn highest_between(a: &[Group], b: &[Group], shares: [Sum; 2]) -> Sum {
        let shares = shares.map(|share| i32x4_splat(share));
        most(a.iter().zip(b).map(|(a, b)| {
            i32x4_add(i32x4_mul(group(*a), shares[0]), i32x4_mul(group(*b), shares[1]))
        }))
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
    use super::{Column, Group, LANES, Row};
    use crate::filter::larger;

    pub type Number = f32;
    pub type Sum = f32;

    pub fn whole(value: f32) -> Sum {
        value
    }

    pub fn blend<const N: usize>(
        a: &[Number; N],
        b: &[Number; N],
        part: usize,
        parts: usize,
    ) -> [Number; N] {
        let far = part as f32 / parts as f32;
        std::array::from_fn(|i| a[i] * (1.0 - far) + b[i] * far)
    }

    pub const fn place(lane: usize, half: usize) -> usize {
        lane + half * LANES
    }

    pub fn round(values: &[f32; LANES], scale: f32) -> Column {
        values.map(|value| (value * scale).trunc())
    }

    pub fn transpose(rows: &[Column; LANES]) -> [Column; LANES] {
        std::array::from_fn(|x| rows.map(|row| row[x]))
    }

    /// Whether the largest component difference exceeds `limit`.
    pub fn apart(a: &Column, b: &Column, limit: f32) -> bool {
        a.iter().zip(b).any(|(a, b)| (a - b).abs() > limit)
    }

    pub fn energy(values: &Column) -> f32 {
        values.iter().map(|value| value * value).sum()
    }

    pub fn shrink(sum: Sum, bits: u32) -> Number {
        sum / (1u32 << bits) as f32
    }

    pub fn real(sum: Sum) -> f32 {
        sum
    }

    fn most(groups: impl Iterator<Item = Group>) -> Sum {
        let most = groups.fold([Sum::NEG_INFINITY; LANES / 2], |most, group| {
            std::array::from_fn(|lane| larger(most[lane], group[lane]))
        });
        most.into_iter().fold(Sum::NEG_INFINITY, larger)
    }

    pub fn highest(groups: &[Group]) -> Sum {
        most(groups.iter().copied())
    }

    /// Same as [`highest`] of the weighted sums of `a` and `b`.
    pub fn highest_between(a: &[Group], b: &[Group], shares: [Sum; 2]) -> Sum {
        most(
            a.iter().zip(b).map(|(a, b)| {
                std::array::from_fn(|lane| a[lane] * shares[0] + b[lane] * shares[1])
            }),
        )
    }

    pub fn add_products(sums: &mut [Sum; LANES], row: &Row, pair: [Number; 2]) {
        for (half, number) in row.as_chunks::<LANES>().0.iter().zip(pair) {
            for (sum, value) in sums.iter_mut().zip(half) {
                *sum += value * number;
            }
        }
    }
}

pub use imp::{
    Number, Sum, add_products, apart, blend, energy, highest, highest_between, place, real, round,
    shrink, transpose, whole,
};
