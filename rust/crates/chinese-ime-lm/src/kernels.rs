//! Matrix operations and elementwise kernels for scalar and Accelerate execution.

#[cfg(target_os = "macos")]
use super::{accelerate, ACCELERATE_MIN_ELEMENTS};
use super::{Matrix, Tensor};

impl Matrix {
    pub(super) fn len(&self) -> usize {
        self.inner.len()
    }

    /// `dot(x, row) * scale[row]`, where the scale is 1 for an unquantized matrix.
    pub(super) fn dot_row(&self, x: &[f32], row: usize, width: usize) -> f32 {
        let span = row * width..(row + 1) * width;
        match &self.inner {
            Tensor::Float(values) => dot(x, &values[span]),
            Tensor::Quantized { values, scales } => dot_i8(x, &values[span]) * scales[row],
        }
    }

    /// 将 token 与位置嵌入直接写入目标行；量化值先乘行缩放，再加位置。
    pub(super) fn embed_row(&self, index: usize, position: &[f32], out: &mut [f32]) {
        let width = out.len();
        let span = index * width..(index + 1) * width;
        match &self.inner {
            Tensor::Float(values) => {
                for ((out, &token), &position) in out.iter_mut().zip(&values[span]).zip(position) {
                    *out = token + position;
                }
            }
            Tensor::Quantized { values, scales } => {
                let scale = scales[index];
                for ((out, &token), &position) in out.iter_mut().zip(&values[span]).zip(position) {
                    *out = f32::from(token) * scale + position;
                }
            }
        }
    }
}

/// Independent accumulators rather than one running sum.
///
/// A single accumulator makes every multiply-add wait for the previous one, so the loop runs at the
/// latency of the fused multiply-add instead of its throughput and leaves most of the core idle.
/// Eight partial sums give the pipeline eight independent chains to interleave. The summation order
/// differs from a serial reduction, which is immaterial here: the result feeds a ranking, and the
/// order was never guaranteed to match the trainer's anyway.
pub(super) fn dot(a: &[f32], b: &[f32]) -> f32 {
    const LANES: usize = 8;
    let mut partial = [0.0f32; LANES];
    let left = a.chunks_exact(LANES);
    let right = b.chunks_exact(LANES);
    let (tail_left, tail_right) = (left.remainder(), right.remainder());
    for (x, y) in left.zip(right) {
        for lane in 0..LANES {
            partial[lane] += x[lane] * y[lane];
        }
    }
    let mut total = partial.iter().sum::<f32>();
    for (x, y) in tail_left.iter().zip(tail_right) {
        total += x * y;
    }
    total
}

/// `out[m][o] = dot(x[m], w[o]) + bias[o]`, with both operands laid out row-major so every dot
/// product runs over contiguous memory.
#[cfg(test)]
pub(super) fn linear(
    x: &[f32],
    w: &Matrix,
    bias: &[f32],
    inputs: usize,
    outputs: usize,
) -> Vec<f32> {
    let mut out = vec![0.0; x.len() / inputs * outputs];
    linear_into(x, w, bias, inputs, outputs, &mut out);
    out
}

pub(super) fn linear_into(
    x: &[f32],
    w: &Matrix,
    bias: &[f32],
    inputs: usize,
    outputs: usize,
    out: &mut [f32],
) {
    let rows = x.len() / inputs;
    if rows == 0 || outputs == 0 {
        return;
    }
    #[cfg(target_os = "macos")]
    if let Tensor::Float(values) = &w.inner {
        if inputs.saturating_mul(outputs) >= ACCELERATE_MIN_ELEMENTS {
            accelerate::sgemm_nt_add_bias(x, values, bias, rows, inputs, outputs, out);
            return;
        }
    }
    for row in 0..rows {
        let source = &x[row * inputs..(row + 1) * inputs];
        let target = &mut out[row * outputs..(row + 1) * outputs];
        for (index, slot) in target.iter_mut().enumerate() {
            *slot = w.dot_row(source, index, inputs) + bias[index];
        }
    }
}

/// The quantized counterpart of `dot`, with the same eight independent accumulators and the same
/// reason for them. The row's scale is applied by the caller, once, rather than to every value:
/// that is the whole point of keeping the weights as `i8`.
pub(super) fn dot_i8(a: &[f32], b: &[i8]) -> f32 {
    const LANES: usize = 8;
    let mut partial = [0.0f32; LANES];
    let left = a.chunks_exact(LANES);
    let right = b.chunks_exact(LANES);
    let (tail_left, tail_right) = (left.remainder(), right.remainder());
    for (x, y) in left.zip(right) {
        for lane in 0..LANES {
            partial[lane] += x[lane] * f32::from(y[lane]);
        }
    }
    let mut total = partial.iter().sum::<f32>();
    for (x, y) in tail_left.iter().zip(tail_right) {
        total += x * f32::from(*y);
    }
    total
}

#[cfg(test)]
pub(super) fn layer_norm(x: &[f32], weight: &[f32], bias: &[f32], width: usize) -> Vec<f32> {
    let mut out = vec![0.0; x.len()];
    layer_norm_into(x, weight, bias, width, &mut out);
    out
}

pub(super) fn layer_norm_into(
    x: &[f32],
    weight: &[f32],
    bias: &[f32],
    width: usize,
    out: &mut [f32],
) {
    let w = &weight[..width];
    let b = &bias[..width];
    let inv_width = 1.0 / width as f32;
    for (source, target) in x.chunks_exact(width).zip(out.chunks_exact_mut(width)) {
        let mean = source.iter().sum::<f32>() * inv_width;
        let variance = source
            .iter()
            .map(|&value| {
                let d = value - mean;
                d * d
            })
            .sum::<f32>()
            * inv_width;
        let inverse = 1.0 / (variance + 1e-5).sqrt();
        for (((slot, &src), &weight), &bias) in target.iter_mut().zip(source).zip(w).zip(b) {
            *slot = (src - mean) * inverse * weight + bias;
        }
    }
}

/// 按最终大小拆分，新增 K、V 直接写入已有可见前缀之后。
#[cfg(test)]
pub(super) fn split_qkv(
    qkv: &[f32],
    rows: usize,
    n_embd: usize,
    prefix_keys: &[f32],
    prefix_values: &[f32],
) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    split_qkv_with_suffix(qkv, rows, n_embd, prefix_keys, prefix_values, None)
}

/// 可选末行与旧前缀一起写入最终 K、V，不生成连续的临时前缀。
#[cfg(test)]
pub(super) fn split_qkv_with_suffix(
    qkv: &[f32],
    rows: usize,
    n_embd: usize,
    prefix_keys: &[f32],
    prefix_values: &[f32],
    suffix: Option<(&[f32], &[f32])>,
) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let mut query = Vec::with_capacity(rows * n_embd);
    let (keys, values) = split_qkv_with_suffix_into(
        qkv,
        rows,
        n_embd,
        prefix_keys,
        prefix_values,
        suffix,
        &mut query,
    );
    (query, keys, values)
}

/// 把 query 写入调用者提供的 scratch，并按既有顺序返回最终 K、V。
pub(super) fn split_qkv_with_suffix_into(
    qkv: &[f32],
    rows: usize,
    n_embd: usize,
    prefix_keys: &[f32],
    prefix_values: &[f32],
    suffix: Option<(&[f32], &[f32])>,
    query: &mut Vec<f32>,
) -> (Vec<f32>, Vec<f32>) {
    let (last_keys, last_values) = suffix.unwrap_or((&[], &[]));
    let width = rows * n_embd;
    query.clear();
    query.reserve(width);
    let mut k = Vec::with_capacity(prefix_keys.len() + last_keys.len() + width);
    let mut v = Vec::with_capacity(prefix_values.len() + last_values.len() + width);
    k.extend_from_slice(prefix_keys);
    v.extend_from_slice(prefix_values);
    k.extend_from_slice(last_keys);
    v.extend_from_slice(last_values);
    for row in 0..rows {
        let source = &qkv[row * 3 * n_embd..(row + 1) * 3 * n_embd];
        query.extend_from_slice(&source[..n_embd]);
        k.extend_from_slice(&source[n_embd..2 * n_embd]);
        v.extend_from_slice(&source[2 * n_embd..]);
    }
    (k, v)
}

#[cfg(target_os = "macos")]
pub(super) fn dequantize_tensor(tensor: &mut Tensor) {
    let Tensor::Quantized { values, scales } = tensor else {
        return;
    };
    let rows = scales.len();
    if rows == 0 {
        *tensor = Tensor::Float(Vec::new());
        return;
    }
    let cols = values.len() / rows;
    let mut dense = vec![0.0f32; values.len()];
    for (dst_row, (src_row, &scale)) in dense
        .chunks_exact_mut(cols)
        .zip(values.chunks_exact(cols).zip(scales.iter()))
    {
        for (dst, &src) in dst_row.iter_mut().zip(src_row) {
            *dst = f32::from(src) * scale;
        }
    }
    *tensor = Tensor::Float(dense);
}

#[cfg(target_os = "macos")]
pub(super) fn softmax_in_place(scores: &mut [f32], highest: f32) -> f32 {
    for score in scores.iter_mut() {
        *score -= highest;
    }
    if scores.len() >= 16 {
        accelerate::exp_in_place(scores);
        scores.iter().sum()
    } else {
        let mut sum = 0.0;
        for score in scores.iter_mut() {
            *score = score.exp();
            sum += *score;
        }
        sum
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn softmax_in_place(scores: &mut [f32], highest: f32) -> f32 {
    let mut sum = 0.0;
    for score in scores.iter_mut() {
        *score = (*score - highest).exp();
        sum += *score;
    }
    sum
}

#[cfg(target_os = "macos")]
pub(super) fn gelu_in_place(values: &mut [f32]) {
    if values.len() < 64 {
        for value in values {
            *value = gelu(*value);
        }
        return;
    }
    let mut exp_buf = [0.0f32; 1024];
    for chunk in values.chunks_mut(exp_buf.len()) {
        let len = chunk.len();
        for (dst, &x) in exp_buf[..len].iter_mut().zip(chunk.iter()) {
            let u = x.abs() * std::f32::consts::FRAC_1_SQRT_2;
            *dst = -u * u;
        }
        accelerate::exp_in_place(&mut exp_buf[..len]);
        for (slot, &exp_val) in chunk.iter_mut().zip(&exp_buf[..len]) {
            let x = *slot;
            let sign = if x < 0.0 { -1.0 } else { 1.0 };
            let u = x.abs() * std::f32::consts::FRAC_1_SQRT_2;
            let t = 1.0 / (1.0 + 0.327_591_1 * u);
            let poly = t
                * (0.254_829_6
                    + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152 + t * 1.061_405_4))));
            let erf_val = sign * (1.0 - poly * exp_val);
            *slot = 0.5 * x * (1.0 + erf_val);
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn gelu_in_place(values: &mut [f32]) {
    for value in values {
        *value = gelu(*value);
    }
}

/// The exact GELU, matching `torch.nn.functional.gelu` with its default settings. The tanh
/// approximation is a different function and the model was not trained with it.
pub(super) fn gelu(x: f32) -> f32 {
    0.5 * x * (1.0 + erf(x * std::f32::consts::FRAC_1_SQRT_2))
}

/// Abramowitz and Stegun 7.1.26, whose error stays below 1.5e-7 across the range.
pub(super) fn erf(x: f32) -> f32 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let poly = t
        * (0.254_829_6
            + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152 + t * 1.061_405_4))));
    sign * (1.0 - poly * (-x * x).exp())
}
