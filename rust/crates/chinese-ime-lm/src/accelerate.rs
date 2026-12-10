#![allow(unsafe_code)]

use std::ffi::c_int;

const CBLAS_ROW_MAJOR: c_int = 101;
const CBLAS_NO_TRANS: c_int = 111;
const CBLAS_TRANS: c_int = 112;

#[link(name = "Accelerate", kind = "framework")]
extern "C" {
    #[link_name = "cblas_sgemm$NEWLAPACK"]
    fn cblas_sgemm(
        order: c_int,
        trans_a: c_int,
        trans_b: c_int,
        m: c_int,
        n: c_int,
        k: c_int,
        alpha: f32,
        a: *const f32,
        lda: c_int,
        b: *const f32,
        ldb: c_int,
        beta: f32,
        c: *mut f32,
        ldc: c_int,
    );

    #[link_name = "cblas_sgemv$NEWLAPACK"]
    fn cblas_sgemv(
        order: c_int,
        trans_a: c_int,
        m: c_int,
        n: c_int,
        alpha: f32,
        a: *const f32,
        lda: c_int,
        x: *const f32,
        inc_x: c_int,
        beta: f32,
        y: *mut f32,
        inc_y: c_int,
    );

    fn vvexpf(y: *mut f32, x: *const f32, n: *const c_int);

    fn vDSP_maxv(a: *const f32, ia: isize, c: *mut f32, n: usize);

    fn vDSP_vsadd(a: *const f32, ia: isize, b: *const f32, c: *mut f32, ic: isize, n: usize);

    fn vDSP_sve(a: *const f32, ia: isize, c: *mut f32, n: usize);
}

/// Computes `out[m, o] = dot(x[m], w[o]) + bias[o]` for row-major `x[rows, inputs]`
/// and `w[outputs, inputs]`.
pub(crate) fn sgemm_nt_add_bias(
    x: &[f32],
    w: &[f32],
    bias: &[f32],
    rows: usize,
    inputs: usize,
    outputs: usize,
    out: &mut [f32],
) {
    if rows == 0 || outputs == 0 {
        return;
    }
    let x_len = rows.checked_mul(inputs).expect("x dimensions overflow");
    let w_len = outputs.checked_mul(inputs).expect("w dimensions overflow");
    let out_len = rows.checked_mul(outputs).expect("out dimensions overflow");
    assert!(x.len() >= x_len);
    assert!(w.len() >= w_len);
    assert!(bias.len() >= outputs);
    assert!(out.len() >= out_len);

    for row in out[..out_len].chunks_exact_mut(outputs) {
        row.copy_from_slice(&bias[..outputs]);
    }
    if inputs == 0 {
        return;
    }

    let m = c_int::try_from(rows).expect("rows exceeds c_int::MAX");
    let n = c_int::try_from(outputs).expect("outputs exceeds c_int::MAX");
    let k = c_int::try_from(inputs).expect("inputs exceeds c_int::MAX");

    // Safety: slice lengths above guarantee all pointer ranges are valid and non-overlapping.
    unsafe {
        if rows == 1 {
            cblas_sgemv(
                CBLAS_ROW_MAJOR,
                CBLAS_NO_TRANS,
                n,
                k,
                1.0,
                w.as_ptr(),
                k,
                x.as_ptr(),
                1,
                1.0,
                out.as_mut_ptr(),
                1,
            );
        } else {
            cblas_sgemm(
                CBLAS_ROW_MAJOR,
                CBLAS_NO_TRANS,
                CBLAS_TRANS,
                m,
                n,
                k,
                1.0,
                x.as_ptr(),
                k,
                w.as_ptr(),
                k,
                1.0,
                out.as_mut_ptr(),
                n,
            );
        }
    }
}

/// Computes `out[m, o] = dot(x[m], w[o])` for row-major `x[rows, inputs]` and `w[outputs, inputs]`.
pub(crate) fn sgemm_nt(
    x: &[f32],
    w: &[f32],
    rows: usize,
    inputs: usize,
    outputs: usize,
    out: &mut [f32],
) {
    if rows == 0 || outputs == 0 {
        return;
    }
    let x_len = rows.checked_mul(inputs).expect("x dimensions overflow");
    let w_len = outputs.checked_mul(inputs).expect("w dimensions overflow");
    let out_len = rows.checked_mul(outputs).expect("out dimensions overflow");
    assert!(x.len() >= x_len);
    assert!(w.len() >= w_len);
    assert!(out.len() >= out_len);

    if inputs == 0 {
        out[..out_len].fill(0.0);
        return;
    }

    let m = c_int::try_from(rows).expect("rows exceeds c_int::MAX");
    let n = c_int::try_from(outputs).expect("outputs exceeds c_int::MAX");
    let k = c_int::try_from(inputs).expect("inputs exceeds c_int::MAX");

    // Safety: slice lengths above guarantee all pointer ranges are valid and non-overlapping.
    unsafe {
        if rows == 1 {
            cblas_sgemv(
                CBLAS_ROW_MAJOR,
                CBLAS_NO_TRANS,
                n,
                k,
                1.0,
                w.as_ptr(),
                k,
                x.as_ptr(),
                1,
                0.0,
                out.as_mut_ptr(),
                1,
            );
        } else {
            cblas_sgemm(
                CBLAS_ROW_MAJOR,
                CBLAS_NO_TRANS,
                CBLAS_TRANS,
                m,
                n,
                k,
                1.0,
                x.as_ptr(),
                k,
                w.as_ptr(),
                k,
                0.0,
                out.as_mut_ptr(),
                n,
            );
        }
    }
}

pub(crate) fn exp_in_place(values: &mut [f32]) {
    if values.is_empty() {
        return;
    }
    let n = c_int::try_from(values.len()).expect("len exceeds c_int::MAX");
    let ptr = values.as_mut_ptr();
    // Safety: vvexpf supports in-place evaluation on a valid contiguous buffer of length `n`.
    unsafe {
        vvexpf(ptr, ptr as *const f32, &n);
    }
}

pub(crate) fn log_sum_exp_in_place(logits: &mut [f32]) -> f32 {
    if logits.is_empty() {
        return f32::NEG_INFINITY;
    }
    let len = logits.len();
    let n = c_int::try_from(len).expect("len exceeds c_int::MAX");
    let mut highest = f32::NEG_INFINITY;
    let mut sum = 0.0f32;
    let ptr = logits.as_mut_ptr();
    // Safety: `logits` is non-empty and contiguous; vDSP_vsadd and vvexpf allow equal src/dst with stride 1.
    unsafe {
        vDSP_maxv(ptr as *const f32, 1, &mut highest, len);
        let neg_highest = -highest;
        vDSP_vsadd(ptr as *const f32, 1, &neg_highest, ptr, 1, len);
        vvexpf(ptr, ptr as *const f32, &n);
        vDSP_sve(ptr as *const f32, 1, &mut sum, len);
    }
    highest + sum.ln()
}

pub(crate) fn log_sum_exp_readonly(logits: &[f32]) -> f32 {
    if logits.is_empty() {
        return f32::NEG_INFINITY;
    }
    let mut highest = f32::NEG_INFINITY;
    // Safety: `logits` is non-empty and contiguous.
    unsafe {
        vDSP_maxv(logits.as_ptr(), 1, &mut highest, logits.len());
    }
    let neg_highest = -highest;
    let mut scratch = [0.0f32; 1024];
    let mut sum = 0.0f32;
    for chunk in logits.chunks(scratch.len()) {
        let len = chunk.len();
        let n = len as c_int;
        let dst = scratch.as_mut_ptr();
        let mut chunk_sum = 0.0f32;
        // Safety: `chunk` has `len <= 1024` and `scratch` has length 1024.
        unsafe {
            vDSP_vsadd(chunk.as_ptr(), 1, &neg_highest, dst, 1, len);
            vvexpf(dst, dst as *const f32, &n);
            vDSP_sve(dst as *const f32, 1, &mut chunk_sum, len);
        }
        sum += chunk_sum;
    }
    highest + sum.ln()
}
