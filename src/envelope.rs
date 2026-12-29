//! 为折线图选取共用的原始行，不改动完整工作表。

// 锯齿等数据可能每次仅剥离一行。每层最多扫描全部行一次，到上限保留剩余原点。
const MAX_DEPTH: usize = 32;

/// 按所有 Y 列中最大的纵向偏差分段，返回从零起算的行号和逐列实测最大绝对误差。
pub fn select(columns: &[Vec<f64>], tolerance: f64) -> Result<(Vec<usize>, Vec<f64>), String> {
    if !tolerance.is_finite() || tolerance <= 0.0 {
        return Err("tolerance must be finite and positive".into());
    }
    if columns.len() < 2 || columns[0].is_empty() {
        return Err("expected nonempty X and at least one Y column".into());
    }
    let (x, ys) = (&columns[0], &columns[1..]);
    if columns
        .iter()
        .any(|c| c.len() != x.len() || c.iter().any(|v| !v.is_finite()))
    {
        return Err("expected equal-length columns of finite numbers".into());
    }
    if x.windows(2).any(|w| w[0] >= w[1]) {
        return Err("X must be strictly increasing".into());
    }

    // 先固定每列极值，避免事后插入极值点导致相邻线段重新超差。
    let mut anchors = vec![0, x.len() - 1];
    for y in ys {
        let (mut min, mut max) = (0, 0);
        for i in 1..y.len() {
            if y[i] < y[min] {
                min = i;
            }
            if y[i] > y[max] {
                max = i;
            }
        }
        anchors.extend([min, max]);
    }
    anchors.sort_unstable();
    anchors.dedup();

    let mut rows = vec![0];
    let mut errors = vec![0.0_f64; ys.len()];
    let mut local = vec![0.0_f64; ys.len()];
    let mut stack = Vec::new();
    for pair in anchors.windows(2) {
        stack.push((pair[0], pair[1], 0));
        while let Some((a, b, depth)) = stack.pop() {
            let dx = x[b] - x[a];
            if b == a + 1 || depth == MAX_DEPTH || !dx.is_finite() {
                rows.extend(a + 1..=b);
                continue;
            }
            local.fill(0.0);
            let mut worst = 0.0;
            let mut split = a;
            'points: for i in a + 1..b {
                let (origin, end, offset) = nearest_origin(x, a, b, i);
                let t = offset / dx;
                for (y, peak) in ys.iter().zip(&mut local) {
                    let dy = y[end] - y[origin];
                    let error = ((y[i] - y[origin]) - t * dy).abs();
                    // 比例下溢后再乘大幅值，实测值可能失真，保留原点。
                    if !error.is_finite() || (t < f64::MIN_POSITIVE && dy != 0.0) {
                        worst = f64::INFINITY;
                        break 'points;
                    }
                    *peak = peak.max(error);
                    if error > worst {
                        worst = error;
                        split = i;
                    }
                }
            }
            if !worst.is_finite() {
                rows.extend(a + 1..=b);
            } else if worst > tolerance {
                // 右段先入栈，输出自然按原始行号升序排列。
                stack.push((split, b, depth + 1));
                stack.push((a, split, depth + 1));
            } else if within_tolerance(x, ys, a, b, tolerance) {
                rows.push(b);
                for (total, peak) in errors.iter_mut().zip(&local) {
                    *total = total.max(*peak);
                }
            } else {
                rows.extend(a + 1..=b);
            }
        }
    }
    Ok((rows, errors))
}

/// 从较近端点量取偏移，避免比例舍入到 1，也无需加回可能吞掉偏差的 Y 基数。
fn nearest_origin(x: &[f64], a: usize, b: usize, i: usize) -> (usize, usize, f64) {
    let left = x[i] - x[a];
    let right = x[b] - x[i];
    if left <= right {
        (a, b, left)
    } else {
        (b, a, right)
    }
}

/// 只复核拟省略的点。观测增量、插值增量和两者之差都向外舍入。
fn within_tolerance(x: &[f64], ys: &[Vec<f64>], a: usize, b: usize, tolerance: f64) -> bool {
    let dx = x[b] - x[a];
    for i in a + 1..b {
        let (origin, end, offset) = nearest_origin(x, a, b, i);
        let lo = (offset.next_down() / dx.next_up()).next_down().max(0.0);
        let hi = (offset.next_up() / dx.next_down()).next_up().min(1.0);
        for y in ys {
            let observed = y[i] - y[origin];
            let dy = y[end] - y[origin];
            if dy == 0.0 {
                if observed != 0.0 && observed.abs().next_up() > tolerance {
                    return false;
                }
                continue;
            }
            let (left, right) = if dy < 0.0 { (hi, lo) } else { (lo, hi) };
            let low = (dy.next_down() * left).next_down();
            let high = (dy.next_up() * right).next_up();
            if !((observed.next_up() - low).next_up() <= tolerance
                && (high - observed.next_down()).next_up() <= tolerance)
            {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_extrema_of_every_series_even_with_loose_tolerance() {
        let columns = [
            vec![0., 1., 2., 3., 4., 5., 6.],
            vec![0., 3., 0., -5., 0., 0., 0.],
            vec![1., 1., -7., 1., 1., 6., 1.],
        ];
        let (rows, errors) = select(&columns, 100.).unwrap();
        assert_eq!(rows, [0, 1, 2, 3, 5, 6]);
        assert_eq!(errors, [2.5, 2.5]);
    }

    #[test]
    fn measures_each_series_on_the_shared_irregular_grid() {
        let columns = [
            vec![0., 0.5, 2., 3., 6., 8., 10.],
            vec![0., 1.01, 4., 5.99, 12., 12.51, 13.],
            vec![0., 0.51, 2., 1.03, -2., -3.99, -6.],
        ];
        let (rows, errors) = select(&columns, 0.05).unwrap();
        assert_eq!(rows, [0, 2, 4, 6]);
        assert!((errors[0] - 0.01).abs() < 1e-14);
        assert!((errors[1] - 0.03).abs() < 1e-14);
    }

    #[test]
    fn rejects_invalid_input() {
        for bad in [0.0, -1.0, f64::INFINITY, f64::NAN] {
            assert!(select(&[vec![0., 1.], vec![2., 3.]], bad).is_err());
        }
        assert!(select(&[], 1.).is_err());
        assert!(select(&[vec![0.]], 1.).is_err());
        assert!(select(&[vec![], vec![]], 1.).is_err());
        assert!(select(&[vec![0., 1.], vec![2.]], 1.).is_err());
        for bad in [0., -1., f64::NAN, f64::INFINITY] {
            assert!(select(&[vec![0., bad], vec![0., 1.]], 1.).is_err());
        }
        assert!(select(&[vec![0., 1.], vec![f64::NAN, 0.]], 1.).is_err());
    }

    #[test]
    fn retains_rows_on_overflow_or_hidden_roundoff() {
        let huge = vec![-f64::MAX, 0., f64::MAX];
        let regular = vec![0., 1., 2.];
        for columns in [
            [huge.clone(), regular.clone()],
            [regular.clone(), huge],
            // 中点的精确偏差是 1，直接浮点插值会得到 0。
            [regular, vec![1e16, 1e16, 1e16 + 2.]],
        ] {
            assert_eq!(select(&columns, 0.5).unwrap(), (vec![0, 1, 2], vec![0.]));
        }
    }

    #[test]
    fn measures_small_offsets_at_either_end_of_large_baselines() {
        let columns = [
            vec![0., 1., 10.],
            vec![1e16, 1e16, 1e16 + 2.],
            vec![-1e16, -1e16, -1e16 - 2.],
        ];
        assert_eq!(select(&columns, 0.5).unwrap(), (vec![0, 2], vec![0.2, 0.2]));
        let near_right = [vec![-1e16, -1., 0.], vec![-1e16, -2., 0.]];
        assert_eq!(select(&near_right, 2.).unwrap(), (vec![0, 2], vec![1.]));
    }

    #[test]
    fn checks_rounded_differences_and_tiny_residuals_before_omitting() {
        let tiny = f64::from_bits(1);
        for (columns, limit) in [
            // 1/3 和它最接近的浮点数相差约 1.85e-17。
            ([vec![0., 1., 3.], vec![0., 1. / 3., 1.]], 1e-18),
            // 实测偏移与端点差分别舍入后，二者算出的偏差为零。
            ([vec![0., 1., 2.], vec![-1e16, 1., 1e16]], 0.5),
            ([vec![0., 1., 3.], vec![0., 0., 5. * tiny]], tiny),
            ([vec![0., 1e-300, 1e300], vec![0., 0., 1e300]], 1e-301),
        ] {
            assert_eq!(select(&columns, limit).unwrap(), (vec![0, 1, 2], vec![0.]));
        }
        let flat = [vec![0., tiny, 2. * tiny], vec![1., 1., 1.]];
        assert_eq!(select(&flat, tiny).unwrap(), (vec![0, 2], vec![0.]));
    }

    #[test]
    fn alternating_noise_falls_back_to_full_rows() {
        let n = 20_000;
        let columns = [
            (0..n).map(|i| i as f64).collect(),
            (0..n).map(|i| (i % 2) as f64).collect(),
        ];
        let (rows, errors) = select(&columns, 0.001).unwrap();
        assert!(rows.into_iter().eq(0..n));
        assert_eq!(errors, [0.]);
    }

    #[test]
    fn dense_curve_with_a_narrow_spike_meets_the_bound_at_every_sample() {
        let x: Vec<_> = (0..=400_000).map(|i| i as f64 / 40_000.).collect();
        let mut y: Vec<_> = x.iter().map(|t| t.sin()).collect();
        for v in &mut y[200_000..200_008] {
            *v += 3.;
        }
        let columns = [x, y];
        let (rows, errors) = select(&columns, 0.001).unwrap();
        assert!(rows.len() < 500);
        let [x, y] = columns;
        let mut peak = 0.0_f64;
        for w in rows.windows(2) {
            let (a, b) = (w[0], w[1]);
            for i in a + 1..b {
                let expected = (y[a] * (x[b] - x[i]) + y[b] * (x[i] - x[a])) / (x[b] - x[a]);
                peak = peak.max((y[i] - expected).abs());
            }
        }
        assert!(peak <= 0.001);
        assert!((peak - errors[0]).abs() < 1e-14);
    }
}
