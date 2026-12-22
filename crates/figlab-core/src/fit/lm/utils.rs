// Adapted from levenberg-marquardt 0.15.0 (MIT). See MIT.txt and Minpack.txt.
use nalgebra::{Dim, RealField, U1, Vector, convert, storage::Storage};
use num_traits::float::Float;
/// Fork: `x * x`. It replaces `Float::powi(x, 2)`, whose result can depend
/// on how the compiler expands it (figlab's clippy.toml forbids `powi`).
#[inline]
pub(crate) fn sq<F: Copy + core::ops::Mul<Output = F>>(x: F) -> F {
    x * x
}

#[inline]
pub(crate) fn epsmch<F: RealField>() -> F {
    F::default_epsilon()
}

#[inline]
pub(crate) fn giant<F: Float>() -> F {
    F::max_value()
}

#[inline]
pub(crate) fn dwarf<F: Float>() -> F {
    F::min_positive_value()
}

#[inline]
pub(crate) fn enorm<F, N, VS>(v: &Vector<F, N, VS>) -> F
where
    F: nalgebra::RealField + Float + Copy,
    N: Dim,
    VS: Storage<F, N, U1>,
{
    let mut s1 = F::zero();
    let mut s2 = F::zero();
    let mut s3 = F::zero();
    let mut x1max = F::zero();
    let mut x3max = F::zero();
    let agiant = Float::sqrt(giant::<F>()) / convert(v.nrows() as f64);
    let rdwarf = Float::sqrt(dwarf());
    for xi in v.iter() {
        let xabs = xi.abs();
        if xabs.is_nan() {
            return xabs;
        }
        if xabs >= agiant || xabs <= rdwarf {
            if xabs > rdwarf {
                // sum for large components
                if xabs > x1max {
                    s1 = F::one() + s1 * sq(x1max / xabs);
                    x1max = xabs;
                } else {
                    s1 += sq(xabs / x1max);
                }
            } else {
                // sum for small components
                if xabs > x3max {
                    s3 = F::one() + s3 * sq(x3max / xabs);
                    x3max = xabs;
                } else if xabs != F::zero() {
                    s3 += sq(xabs / x3max);
                }
            }
        } else {
            s2 += xabs * xabs;
        }
    }

    if !s1.is_zero() {
        x1max * Float::sqrt(s1 + (s2 / x1max) / x1max)
    } else if !s2.is_zero() {
        Float::sqrt(if s2 >= x3max {
            s2 * (F::one() + (x3max / s2) * (x3max * s3))
        } else {
            x3max * ((s2 / x3max) + (x3max * s3))
        })
    } else {
        x3max * Float::sqrt(s3)
    }
}

#[inline]
/// Dot product between two vectors
pub(crate) fn dot<F, N, AS, BS>(a: &Vector<F, N, AS>, b: &Vector<F, N, BS>) -> F
where
    F: nalgebra::RealField + Copy,
    N: Dim,
    AS: Storage<F, N, U1>,
    BS: Storage<F, N, U1>,
{
    // To achieve floating point equality with MINPACK
    // the dot product implementation from nalgebra must not
    // be used.
    let mut dot = F::zero();
    for (x, y) in a.iter().zip(b.iter()) {
        dot += *x * *y;
    }
    dot
}
