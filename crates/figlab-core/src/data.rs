//! Storage types in the compute worker. Numeric expressions use [`shaped`]
//! separately, so a load, lookup or copy never rounds a 64-bit integer.

mod functions;
mod stored;
pub use stored::Stored;
mod text;
pub use text::TextValue;

use crate::array::{Coordinates, NumericArray};
use crate::names::NameError;
use crate::shaped::{self, ArrayError, IndexError, Selector, Shape, Value};
use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::Arc;

pub(crate) const LIMIT: usize = 2_000_000_000;
/// Charge the native size of a text slot on both targets, as in Quick Plot.
pub const TEXT_SLOT: usize = 24;

// Derive the index type and byte count from the same table as the buffers.
macro_rules! storage {
    ($( $(#[$attr:meta])* $kind:ident($ty:ty)),+ $(,)?) => {
        /// Element type, independent of the shape and coordinates.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum ElementType {
            $( $(#[$attr])* $kind, )+
        }

        /// Samples in x-fastest order. Floating-point NaNs keep their position.
        #[derive(Debug, PartialEq)]
        pub enum Samples {
            $( $(#[$attr])* $kind(Vec<$ty>), )+
        }

        enum Sample {
            $( $kind($ty), )+
        }

        /// One checked point in the original storage type. A point never
        /// keeps its source buffer alive after a read.
        pub struct StoredPoint(Sample);

        impl StoredPoint {
            /// The type of this sample, before conversion to a number.
            pub fn element_type(&self) -> ElementType {
                match self.0 { $( Sample::$kind(_) => ElementType::$kind, )+ }
            }
        }

        impl Samples {
            /// The type of the stored samples.
            pub fn element_type(&self) -> ElementType {
                match self { $( Self::$kind(_) => ElementType::$kind, )+ }
            }

            fn len(&self) -> usize {
                match self { $( Self::$kind(v) => v.len(), )+ }
            }

            fn repeated(&self, n: usize, budget: usize) -> Result<Self, ArrayError> {
                if let Self::Text(v) = self {
                    return functions::repeat_text(v, n, budget);
                }
                Ok(match self {
                    $(Self::$kind(v) => {
                        let mut out = reserve::<$ty>(n, budget)?;
                        while out.len() < n {
                            out.extend_from_slice(v);
                        }
                        Self::$kind(out)
                    },)+
                })
            }

            fn bytes(&self) -> usize {
                if let Self::Text(v) = self {
                    let slots = v.capacity().saturating_mul(TEXT_SLOT);
                    return v.iter().flatten().fold(slots, |n, s| n.saturating_add(s.capacity()));
                }
                match self { $( Self::$kind(v) => v.capacity() * size_of::<$ty>(), )+ }
            }

            // Text has variable-sized samples. Its own path accounts for
            // every copied string before publishing a result.
            fn gather(&self, slice: shaped::Slice, n: usize, budget: usize) -> Result<Self, WriteError> {
                if matches!(self, Self::Text(_)) {
                    return Err(WriteError::TypeMismatch);
                }
                match self {
                    $( Self::$kind(v) => {
                        let mut result = reserve::<$ty>(n, budget)?;
                        result.extend(slice.offsets().map(|i| &v[i]).cloned());
                        Ok(Self::$kind(result))
                    } )+
                }
            }

            fn point(&self, index: usize) -> StoredPoint {
                match self {
                    $( Self::$kind(v) => StoredPoint(Sample::$kind(v[index].clone())), )+
                }
            }

            fn put(&mut self, source: &Stored, slice: shaped::Slice) {
                // assign_stored has checked every sign change before any write.
                match source {
                    Stored::Point(point) => match (self, &point.0) {
                        (Self::Int64(to), Sample::Uint64(value)) => {
                            for i in slice.offsets() { to[i] = *value as i64; }
                        }
                        (Self::Uint64(to), Sample::Int64(value)) => {
                            for i in slice.offsets() { to[i] = *value as u64; }
                        }
                        $( (Self::$kind(to), Sample::$kind(value)) => {
                            for offset in slice.offsets() {
                                to[offset].clone_from(value);
                            }
                        } )+
                        _ => unreachable!("checked point type"),
                    },
                    Stored::Array(array) => match (self, array.samples()) {
                        (Self::Int64(to), Self::Uint64(from)) => {
                            for (i, &v) in slice.offsets().zip(from) { to[i] = v as i64; }
                        }
                        (Self::Uint64(to), Self::Int64(from)) => {
                            for (i, &v) in slice.offsets().zip(from) { to[i] = v as u64; }
                        }
                        $( (Self::$kind(to), Self::$kind(from)) => {
                            for (offset, value) in slice.offsets().zip(from) {
                                to[offset].clone_from(value);
                            }
                        } )+
                        _ => unreachable!("checked array type"),
                    },
                }
            }
        }
    };
}

storage! {
    /// IEEE binary64.
    Float64(f64),
    /// IEEE binary32.
    Float32(f32),
    /// Signed 8-bit integer.
    Int8(i8),
    /// Signed 16-bit integer.
    Int16(i16),
    /// Signed 32-bit integer.
    Int32(i32),
    /// Signed 64-bit integer.
    Int64(i64),
    /// Unsigned 8-bit integer.
    Uint8(u8),
    /// Unsigned 16-bit integer.
    Uint16(u16),
    /// Unsigned 32-bit integer.
    Uint32(u32),
    /// Unsigned 64-bit integer.
    Uint64(u64),
    /// Seconds since 1970-01-01T00:00:00.
    DateTime(f64),
    /// Real and imaginary components. No arithmetic in the MVP.
    Complex128([f64; 2]),
    /// UTF-8 text. Missing (`None`) differs from an empty string.
    Text(Option<String>),
}

/// A storage or assignment failure. The runner supplies the source position.
#[derive(Debug, PartialEq)]
pub enum WriteError {
    /// Name lookup or conflict.
    Name(NameError),
    /// Assignment has no destination.
    Undefined(String),
    /// The source and destination types do not agree.
    TypeMismatch,
    /// This value cannot be stored exactly in the destination integer type.
    IntegerConversion(f64),
    /// Invalid dimension for an attribute.
    Dimension,
    /// Invalid size, shape or coordinates.
    Array(ArrayError),
    /// An invalid selector or assignment to a single coordinate.
    Index(IndexError),
}

// An already checked Array converts to itself without error.
impl From<std::convert::Infallible> for WriteError {
    fn from(error: std::convert::Infallible) -> Self {
        match error {}
    }
}

impl From<NameError> for WriteError {
    fn from(error: NameError) -> Self {
        Self::Name(error)
    }
}

impl From<ArrayError> for WriteError {
    fn from(error: ArrayError) -> Self {
        Self::Array(error)
    }
}

impl From<IndexError> for WriteError {
    fn from(error: IndexError) -> Self {
        match error {
            IndexError::Array(error) => Self::Array(error),
            _ => Self::Index(error),
        }
    }
}

impl WriteError {
    /// Diagnostic in spec/errors.json, when defined.
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::Name(error) => Some(error.code()),
            Self::Undefined(_) => Some("E3007"),
            Self::TypeMismatch => Some("E4004"),
            Self::IntegerConversion(_) => Some("E5005"),
            Self::Dimension => Some("E4005"),
            Self::Array(error) => error.code(),
            Self::Index(error) => error.code(),
        }
    }
}

impl ElementType {
    /// Validate a binary64 assignment before casting or writing any samples.
    pub fn check_number(self, value: f64) -> Result<(), WriteError> {
        // The exclusive upper bound is a power of two. Both i64::MAX
        // and u64::MAX round UP to this invalid bound when cast to f64.
        let (min, end) = match self {
            Self::Int8 => (-128., 128.),
            Self::Int16 => (-32768., 32768.),
            Self::Int32 => (-2147483648., 2147483648.),
            Self::Int64 => (i64::MIN as f64, -(i64::MIN as f64)),
            Self::Uint8 => (0., 256.),
            Self::Uint16 => (0., 65536.),
            Self::Uint32 => (0., 4294967296.),
            Self::Uint64 => (0., (1_u128 << 64) as f64),
            Self::Float64 | Self::Float32 | Self::DateTime => return Ok(()),
            Self::Text | Self::Complex128 => return Err(WriteError::TypeMismatch),
        };
        if (min..end).contains(&value) && value == value.trunc() {
            Ok(())
        } else {
            Err(WriteError::IntegerConversion(value))
        }
    }
}

/// A vector or matrix and its attributes. Sample buffers stay immutable
/// while a plot or an earlier version of an array still refers to them.
#[derive(Debug, Clone)]
pub struct Array {
    shape: Shape,
    samples: Arc<Samples>,
    coordinates: Arc<[Option<Coordinates>; 2]>,
    labels: [Option<Arc<Vec<String>>>; 2],
    unit: Arc<String>,
    note: Arc<String>,
    preamble: Arc<[String]>,
    // Existing line selectors key their caches by the address of this view.
    column: OnceCell<Rc<NumericArray>>,
}

impl Array {
    fn check_buffer(shape: Shape, samples: &Samples, limit: usize) -> Result<(), ArrayError> {
        if shape.point_count()? != samples.len() {
            return Err(ArrayError::InvalidLength);
        }
        if samples.bytes() > limit {
            return Err(ArrayError::TooLarge);
        }
        Ok(())
    }

    /// Take ownership of a complete buffer. Each dimension starts unset.
    pub fn new(shape: Shape, samples: Samples) -> Result<Self, ArrayError> {
        Self::check_buffer(shape, &samples, LIMIT)?;
        Ok(Self {
            shape,
            samples: Arc::new(samples),
            coordinates: Arc::new([None, None]),
            labels: [None, None],
            unit: Arc::default(),
            note: Arc::default(),
            preamble: Arc::default(),
            column: OnceCell::new(),
        })
    }

    /// Take a numeric expression result without copying its values or axes.
    pub fn from_expression(mut array: shaped::Array, unit: String) -> Self {
        let mut coordinates = [None, None];
        for (out, axis) in coordinates.iter_mut().zip(array.coordinates_mut()) {
            *out = axis.take();
        }
        Self {
            shape: array.shape(),
            samples: Arc::new(Samples::Float64(array.into_values())),
            coordinates: Arc::new(coordinates),
            labels: [None, None],
            unit: Arc::new(unit),
            note: Arc::default(),
            preamble: Arc::default(),
            column: OnceCell::new(),
        }
    }

    /// Number of points per dimension.
    pub fn shape(&self) -> Shape {
        self.shape
    }

    /// Borrow the original storage with no conversion.
    pub fn samples(&self) -> &Samples {
        &self.samples
    }

    /// One slot per dimension, with x first.
    pub fn coordinates(&self) -> &[Option<Coordinates>] {
        &self.coordinates[..self.shape.dimensions()]
    }

    /// Set or clear an axis. Axis numbers start at zero (x).
    pub fn set_coordinates(
        &mut self,
        axis: usize,
        value: Option<Coordinates>,
    ) -> Result<(), WriteError> {
        if axis >= self.shape.dimensions() {
            return Err(WriteError::Dimension);
        }
        if let Some(axes) = Arc::get_mut(&mut self.coordinates) {
            axes[axis] = value;
        } else {
            // A plot or an earlier version still owns the original axes.
            // Never clone the unit that the caller is about to discard.
            let mut axes = [None, None];
            let other = 1 - axis;
            if let Some(kept) = &self.coordinates[other] {
                let incoming = value.as_ref().map_or(0, |axis| axis.unit.capacity());
                let available = LIMIT
                    .checked_sub(self.bytes())
                    .and_then(|n| n.checked_sub(incoming))
                    .ok_or(ArrayError::TooLarge)?;
                if kept.unit.len() > available {
                    return Err(ArrayError::TooLarge.into());
                }
                axes[other] = Some(copy_axis(kept)?);
            }
            axes[axis] = value;
            self.coordinates = Arc::new(axes);
        }
        self.column.take();
        Ok(())
    }

    /// One optional list of category labels per dimension.
    pub fn labels(&self) -> &[Option<Arc<Vec<String>>>] {
        &self.labels[..self.shape.dimensions()]
    }

    /// Set or clear labels. Each point on the axis needs one label.
    pub fn set_labels(
        &mut self,
        axis: usize,
        labels: Option<Vec<String>>,
    ) -> Result<(), WriteError> {
        let length = match (self.shape, axis) {
            (Shape::Vector(n), 0) | (Shape::Matrix { columns: n, .. }, 0) => n,
            (Shape::Matrix { rows, .. }, 1) => rows,
            _ => return Err(WriteError::Dimension),
        };
        if labels.as_ref().is_some_and(|v| v.len() != length) {
            return Err(ArrayError::InvalidLength.into());
        }
        self.labels[axis] = labels.map(Arc::new);
        self.column.take();
        Ok(())
    }

    /// Unit of the samples, independent of the axis units.
    pub fn unit(&self) -> &str {
        &self.unit
    }

    /// Use an empty string for no data unit.
    pub fn set_unit(&mut self, unit: String) {
        self.unit = Arc::new(unit);
        self.column.take();
    }

    pub(crate) fn preamble(&self) -> &[String] {
        &self.preamble
    }

    /// Count retained buffers using the allocated capacities. Imported
    /// columns share one preamble, so include it only once per file.
    pub fn stored_bytes(&self, include_preamble: bool) -> usize {
        let mut bytes = self
            .bytes()
            .saturating_add(self.unit.capacity())
            .saturating_add(self.note.capacity());
        if include_preamble {
            for line in self.preamble.iter() {
                bytes = bytes
                    .saturating_add(TEXT_SLOT)
                    .saturating_add(line.capacity());
            }
        }
        bytes
    }

    /// Read the note, including the original metadata lines of an import.
    pub fn note_lines(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.note.as_str()).chain(self.preamble.iter().map(String::as_str))
    }

    /// Importers share the file's original metadata across all columns.
    pub fn set_note(&mut self, note: String, preamble: Arc<[String]>) {
        self.note = Arc::new(note);
        self.preamble = preamble;
        self.column.take();
    }

    pub(crate) fn column(&self) -> Option<Rc<NumericArray>> {
        if !matches!(self.shape, Shape::Vector(_))
            || !matches!(self.samples(), Samples::Float64(_) | Samples::DateTime(_))
        {
            return None;
        }
        Some(Rc::clone(self.column.get_or_init(|| {
            Rc::new(NumericArray {
                samples: Arc::clone(&self.samples),
                order: Default::default(),
                axes: Arc::clone(&self.coordinates),
                dimension_labels: self.labels[0].clone(),
                data_unit: Arc::clone(&self.unit),
                note: Arc::clone(&self.note),
                note_preamble: Arc::clone(&self.preamble),
            })
        })))
    }

    /// Materialize binary64 values only for a numeric expression. The caller
    /// reserves space for all other live data before passing the budget.
    pub fn to_numbers(&self, budget: usize) -> Result<shaped::Array, WriteError> {
        if matches!(self.samples(), Samples::Text(_) | Samples::Complex128(_)) {
            return Err(WriteError::TypeMismatch);
        }
        let mut available = budget.min(
            LIMIT
                .checked_sub(self.bytes())
                .ok_or(ArrayError::TooLarge)?,
        );
        for axis in self.coordinates().iter().flatten() {
            available = available
                .checked_sub(axis.unit.len())
                .ok_or(ArrayError::TooLarge)?;
        }
        let n = self.samples.len();
        if n > available / size_of::<f64>() {
            return Err(ArrayError::TooLarge.into());
        }
        let mut out = Vec::new();
        out.try_reserve_exact(n).map_err(|_| ArrayError::TooLarge)?;
        self.for_each_number(|number| out.push(number))?;
        let mut result = shaped::Array::new(self.shape, out)?;
        for (dest, source) in result.coordinates_mut().iter_mut().zip(self.coordinates()) {
            *dest = source.as_ref().map(copy_axis).transpose()?;
        }
        Ok(result)
    }

    fn for_each_number(&self, apply: impl FnMut(f64)) -> Result<(), WriteError> {
        macro_rules! convert {
            ($v:expr) => {
                $v.iter().map(|&x| x as f64).for_each(apply)
            };
        }
        match self.samples() {
            Samples::Float64(v) | Samples::DateTime(v) => convert!(v),
            Samples::Float32(v) => v
                .iter()
                .map(|&x| {
                    // Cross-width casts can produce target-dependent NaN payloads.
                    if x.is_nan() {
                        f64::from_bits(0x7ff8_0000_0000_0000)
                    } else {
                        f64::from(x)
                    }
                })
                .for_each(apply),
            Samples::Int8(v) => convert!(v),
            Samples::Int16(v) => convert!(v),
            Samples::Int32(v) => convert!(v),
            Samples::Int64(v) => convert!(v),
            Samples::Uint8(v) => convert!(v),
            Samples::Uint16(v) => convert!(v),
            Samples::Uint32(v) => convert!(v),
            Samples::Uint64(v) => convert!(v),
            Samples::Text(_) | Samples::Complex128(_) => return Err(WriteError::TypeMismatch),
        }
        Ok(())
    }

    /// Sample buffers, axis units and category labels charged to an operation.
    pub fn bytes(&self) -> usize {
        self.additional_bytes(None)
    }

    // Cloned arrays share these buffers independently. Check identity before
    // walking any strings, even when only the metadata has changed.
    fn additional_bytes(&self, counted: Option<&Self>) -> usize {
        let mut bytes = 0usize;
        if !counted.is_some_and(|a| Arc::ptr_eq(&a.samples, &self.samples)) {
            bytes = self.samples.bytes();
        }
        if !counted.is_some_and(|a| Arc::ptr_eq(&a.coordinates, &self.coordinates)) {
            for axis in self.coordinates().iter().flatten() {
                bytes = bytes.saturating_add(axis.unit.capacity());
            }
        }
        for labels in self.labels().iter().flatten() {
            if counted.is_some_and(|a| {
                a.labels()
                    .iter()
                    .flatten()
                    .any(|old| Arc::ptr_eq(old, labels))
            }) {
                continue;
            }
            bytes = bytes.saturating_add(labels.capacity().saturating_mul(TEXT_SLOT));
            for label in labels.iter() {
                bytes = bytes.saturating_add(label.capacity());
            }
        }
        bytes
    }

    fn assignment_space(&self, rhs: &Value, limit: usize) -> Result<usize, ArrayError> {
        let operand = match rhs {
            Value::Scalar(_) => 0,
            Value::Array(array) => array.bytes(),
        };
        limit
            .checked_sub(self.bytes())
            .and_then(|n| n.checked_sub(operand))
            .ok_or(ArrayError::TooLarge)
    }

    fn check_axes(&self, shape: Shape, axes: &[Option<Coordinates>]) -> Result<(), ArrayError> {
        if self.shape != shape {
            return Err(ArrayError::ShapeMismatch {
                left: self.shape,
                right: shape,
            });
        }
        for (i, (left, right)) in self.coordinates().iter().zip(axes).enumerate() {
            if let (Some(x), Some(y)) = (left, right)
                && !shaped::same_axis(x, y)
            {
                return Err(ArrayError::CoordinateConflict {
                    dimension: i + 1,
                    left: 0,
                    right: 1,
                });
            }
        }
        Ok(())
    }

    pub(crate) fn assign_array(&mut self, rhs: &Self, remaining: usize) -> Result<(), WriteError> {
        if self.samples.element_type() != rhs.samples.element_type() {
            return Err(WriteError::TypeMismatch);
        }
        self.check_axes(rhs.shape, rhs.coordinates())?;
        // The destination keeps its attributes. Only its sample charge changes.
        if rhs.samples.bytes().saturating_sub(self.samples.bytes()) > remaining {
            return Err(ArrayError::TooLarge.into());
        }
        self.samples = Arc::clone(&rhs.samples);
        self.column.take();
        Ok(())
    }

    pub(crate) fn assign_numbers(
        &mut self,
        selectors: Option<&[Selector]>,
        rhs: &Value,
        budget: usize,
    ) -> Result<(), WriteError> {
        let kind = self.samples.element_type();
        if matches!(kind, ElementType::Text | ElementType::Complex128) {
            return Err(WriteError::TypeMismatch);
        }
        let writes = selectors
            .map(|s| shaped::assignment(self.shape, self.coordinates(), s, rhs))
            .transpose()?;
        let values = match rhs {
            Value::Scalar(v) => std::slice::from_ref(v),
            Value::Array(a) => {
                if writes.is_none() {
                    self.check_axes(a.shape(), a.coordinates())?;
                }
                a.values()
            }
        };
        // Check a scalar once even for an empty range. An array operand
        // already has the selected shape, so this checks every write.
        for &value in values {
            kind.check_number(value)?;
        }
        let available = budget.min(self.assignment_space(rhs, LIMIT)?);
        if writes
            .as_ref()
            .is_some_and(|iter| iter.clone().next().is_none())
        {
            return Ok(());
        }
        let n = self.samples.len();
        macro_rules! store {
            ($variant:ident, $ty:ty) => {
                store!($variant, $ty, |x| x as $ty)
            };
            ($variant:ident, $ty:ty, $cast:expr) => {{
                let cast = $cast;
                if let Some(writes) = writes {
                    // Even the last fallible operation must precede the first
                    // write. Keep untouched samples in their original type.
                    let mut copy = None;
                    let target = if let Some(Samples::$variant(v)) = Arc::get_mut(&mut self.samples)
                    {
                        v
                    } else {
                        let Samples::$variant(old) = self.samples() else {
                            unreachable!("dispatch uses the stored element type")
                        };
                        let mut out = reserve::<$ty>(n, available)?;
                        out.extend_from_slice(old);
                        copy.insert(out)
                    };
                    for (index, value) in writes {
                        target[index] = cast(value);
                    }
                    copy.map(Samples::$variant)
                } else {
                    let mut out = reserve::<$ty>(n, available)?;
                    if let [one] = values {
                        out.resize(n, cast(*one));
                    } else {
                        out.extend(values.iter().copied().map(cast));
                    }
                    Some(Samples::$variant(out))
                }
            }};
        }
        let next = match kind {
            ElementType::Float64 => store!(Float64, f64),
            ElementType::DateTime => store!(DateTime, f64),
            ElementType::Float32 => store!(Float32, f32, |x: f64| {
                if x.is_nan() {
                    f32::from_bits(0x7fc0_0000)
                } else {
                    x as f32
                }
            }),
            ElementType::Int8 => store!(Int8, i8),
            ElementType::Int16 => store!(Int16, i16),
            ElementType::Int32 => store!(Int32, i32),
            ElementType::Int64 => store!(Int64, i64),
            ElementType::Uint8 => store!(Uint8, u8),
            ElementType::Uint16 => store!(Uint16, u16),
            ElementType::Uint32 => store!(Uint32, u32),
            ElementType::Uint64 => store!(Uint64, u64),
            ElementType::Text | ElementType::Complex128 => return Err(WriteError::TypeMismatch),
        };
        if let Some(next) = next {
            self.samples = Arc::new(next);
        }
        self.column.take();
        Ok(())
    }
}

fn reserve<T>(n: usize, available: usize) -> Result<Vec<T>, ArrayError> {
    if n > available / size_of::<T>() {
        return Err(ArrayError::TooLarge);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(n).map_err(|_| ArrayError::TooLarge)?;
    Ok(out)
}

fn copy_axis(axis: &Coordinates) -> Result<Coordinates, ArrayError> {
    let mut unit = String::new();
    unit.try_reserve_exact(axis.unit.len())
        .map_err(|_| ArrayError::TooLarge)?;
    unit.push_str(&axis.unit);
    Ok(Coordinates {
        start: axis.start,
        step: axis.step,
        unit,
    })
}

impl TryFrom<NumericArray> for Array {
    type Error = ArrayError;

    fn try_from(column: NumericArray) -> Result<Self, Self::Error> {
        let shape = Shape::Vector(column.len());
        Self::check_buffer(shape, &column.samples, LIMIT)?;
        if column
            .dimension_labels
            .as_ref()
            .is_some_and(|labels| labels.len() != column.len())
        {
            return Err(ArrayError::InvalidLength);
        }
        Ok(Self {
            shape,
            samples: column.samples,
            coordinates: column.axes,
            labels: [column.dimension_labels, None],
            unit: column.data_unit,
            note: column.note,
            preamble: column.note_preamble,
            column: OnceCell::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(capacity: usize) -> Coordinates {
        let mut unit = String::with_capacity(capacity);
        unit.push('s');
        Coordinates {
            start: 0.,
            step: 1.,
            unit,
        }
    }

    #[test]
    fn sharing_a_larger_buffer_reserves_only_the_growth_before_writing() {
        let text = |s: &str| {
            Array::new(Shape::Vector(1), Samples::Text(vec![Some(s.to_owned())])).unwrap()
        };
        let mut dst = text("old");
        let mut src = text("new value");
        src.set_unit("a longer source unit".into());
        dst.set_unit("V".into());
        let growth = src.samples.bytes() - dst.samples.bytes();
        let old = dst.samples.clone();
        assert!(matches!(
            dst.assign_array(&src, growth - 1),
            Err(WriteError::Array(ArrayError::TooLarge))
        ));
        assert!(Arc::ptr_eq(&dst.samples, &old));
        dst.assign_array(&src, growth).unwrap();
        assert!(Arc::ptr_eq(&dst.samples, &src.samples));
        assert_eq!(dst.unit(), "V");
        dst.assign_array(&text(""), 0).unwrap();
    }

    #[test]
    fn both_targets_count_reserved_text_slots_and_string_capacities() {
        let mut cells = Vec::with_capacity(5);
        let mut label = String::with_capacity(37);
        label.push('a');
        let bytes = cells.capacity() * 24 + label.capacity();
        cells.extend([None, Some(label)]);
        let buffer = Samples::Text(cells);
        assert_eq!(buffer.bytes(), bytes);
        assert_eq!(
            Array::check_buffer(Shape::Vector(2), &buffer, bytes - 1),
            Err(ArrayError::TooLarge)
        );
        assert_eq!(
            Array::check_buffer(Shape::Vector(2), &buffer, bytes),
            Ok(())
        );
    }

    #[test]
    fn check_capacity_even_for_short_numeric_columns() {
        let mut values = Vec::with_capacity(8);
        values.push(1.);
        let bytes = values.capacity() * 8;
        let column = NumericArray::new(values);
        assert_eq!(
            Array::check_buffer(Shape::Vector(1), &column.samples, bytes - 1),
            Err(ArrayError::TooLarge)
        );
        assert_eq!(
            Array::check_buffer(Shape::Vector(usize::MAX), &column.samples, bytes),
            Err(ArrayError::TooLarge)
        );
    }

    #[test]
    fn assignment_accounts_for_spare_capacity_and_all_coordinate_units() {
        let shape = Shape::Matrix {
            columns: 1,
            rows: 1,
        };
        let mut old = Vec::<i16>::with_capacity(4);
        old.push(8);
        let mut values = Vec::<f64>::with_capacity(9);
        values.push(2.);
        let x = axis(19);
        let y = axis(23);
        let bytes =
            old.capacity() * 2 + values.capacity() * 8 + x.unit.capacity() + y.unit.capacity();
        let mut dest = Array::new(shape, Samples::Int16(old)).unwrap();
        dest.set_coordinates(0, Some(x)).unwrap();
        let mut next = shaped::Array::new(shape, values).unwrap();
        next.coordinates_mut()[1] = Some(y);
        let rhs = Value::Array(next);
        assert_eq!(dest.assignment_space(&rhs, bytes + 2), Ok(2));
        assert_eq!(
            dest.assignment_space(&rhs, bytes - 1),
            Err(ArrayError::TooLarge)
        );
    }
}
