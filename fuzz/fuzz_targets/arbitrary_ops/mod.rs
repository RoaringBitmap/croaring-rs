use croaring::{Bitmap, Portable};
use libfuzzer_sys::arbitrary::{self, Arbitrary, Unstructured};
use std::mem;
use std::num::NonZeroUsize;
use std::ops::RangeInclusive;

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct Num(pub u32);

pub const MAX_NUM: u32 = 0x1_0000 * 4;

impl<'a> Arbitrary<'a> for Num {
    fn arbitrary(u: &mut Unstructured<'a>) -> arbitrary::Result<Self> {
        Ok(Self(u.int_in_range(0..=(MAX_NUM - 1))?))
    }
}

#[derive(Arbitrary, Debug)]
pub enum MutableBitmapOperation {
    Add(Num),
    AddChecked(Num),
    AddMany(Vec<Num>),
    AddRange(RangeInclusive<Num>),
    RemoveRange(RangeInclusive<Num>),
    Clear,
    Remove(Num),
    RemoveChecked(Num),
    FlipInplace(RangeInclusive<Num>),
    ShrinkToFit,
    RunOptimize,
    RemoveRunCompression,
    // Probably turn it into a bitmap
    MakeBitmap { key: u16 },
    MakeRange { key: u16 },
}

#[derive(Arbitrary, Debug)]
pub enum ReadBitmapOp {
    ContainsRange(RangeInclusive<Num>),
    Contains(Num),
    RangeCardinality(RangeInclusive<Num>),
    Cardinality,
    Flip(RangeInclusive<Num>),
    ToVec,
    GetPortableSerializedSizeInBytes,
    GetNativeSerializedSizeInBytes,
    GetFrozenSerializedSizeInBytes,
    IsEmpty,
    AddOffset(i64),
    IntersectWithRange(RangeInclusive<Num>),
    Minimum,
    Maximum,
    Rank(Num),
    Index(Num),
    Select(Num),
    Statistics,
    Clone,
    Debug,
    WithIter(Vec<IterOperation>),
    FromBitsetWords { last: Num },
}

#[derive(Arbitrary, Debug)]
pub enum BitmapCompOperation {
    Eq,
    IsSubset,
    IsStrictSubset,
    Intersect,
    JacardIndex,
    And,
    Or,
    Xor,
    AndNot,
}

#[derive(Arbitrary, Debug)]
pub enum IterOperation {
    ResetAtOrAfter(u32),
    ReadNext,
    NextMany(u16),
}

impl MutableBitmapOperation {
    pub fn on_roaring(&self, b: &mut Bitmap) {
        match *self {
            MutableBitmapOperation::Add(i) => {
                b.add(i.0);
            }
            MutableBitmapOperation::AddChecked(i) => {
                b.add_checked(i.0);
            }
            MutableBitmapOperation::AddMany(ref items) => {
                let items: &[u32] = unsafe { mem::transmute(&items[..]) };
                b.add_many(&items);
            }
            MutableBitmapOperation::AddRange(ref r) => {
                b.add_range(r.start().0..=r.end().0);
            }
            MutableBitmapOperation::RemoveRange(ref r) => {
                b.remove_range(r.start().0..=r.end().0);
            }
            MutableBitmapOperation::Clear => {
                b.clear();
            }
            MutableBitmapOperation::Remove(i) => {
                b.remove(i.0);
            }
            MutableBitmapOperation::RemoveChecked(i) => {
                b.remove_checked(i.0);
            }
            MutableBitmapOperation::FlipInplace(ref r) => {
                b.flip_inplace(r.start().0..=r.end().0);
            }
            MutableBitmapOperation::ShrinkToFit => {
                b.shrink_to_fit();
            }
            MutableBitmapOperation::RunOptimize => {
                b.run_optimize();
            }
            MutableBitmapOperation::RemoveRunCompression => {
                b.remove_run_compression();
            }
            MutableBitmapOperation::MakeBitmap { key } => {
                let key = u32::from(key);
                let start = key * 0x1_0000;
                let end = start + 9 * 1024;
                for i in (start..end).step_by(2) {
                    b.add(i);
                }
            }
            MutableBitmapOperation::MakeRange { key } => {
                let key = u32::from(key);
                let start = key * 0x1_0000;
                let end = start + 0x0_FFFF;
                b.add_range(start..=end)
            }
        }
        b.internal_validate().unwrap();
        b.remove_range(MAX_NUM..);
        b.internal_validate().unwrap();
    }
}

impl BitmapCompOperation {
    pub fn on_roaring(&self, lhs: &mut Bitmap, rhs: &Bitmap) {
        match *self {
            BitmapCompOperation::Eq => {
                _ = lhs == rhs;
                assert_eq!(lhs, lhs);
            }
            BitmapCompOperation::IsSubset => {
                _ = lhs.is_subset(rhs);
                assert!(lhs.is_subset(lhs));
            }
            BitmapCompOperation::IsStrictSubset => {
                _ = lhs.is_strict_subset(rhs);
                assert!(!lhs.is_strict_subset(lhs));
            }
            BitmapCompOperation::Intersect => {
                _ = lhs.intersect(rhs);
                assert!(lhs.is_empty() || lhs.intersect(lhs));
            }
            BitmapCompOperation::JacardIndex => {
                _ = lhs.jaccard_index(rhs);
                _ = lhs.jaccard_index(lhs);
            }
            BitmapCompOperation::And => {
                assert_eq!(lhs.and(lhs), *lhs);

                let res = lhs.and(rhs);
                res.internal_validate().unwrap();
                assert_eq!(res.cardinality(), lhs.and_cardinality(rhs));
                let mut from_serialized = lhs.clone();
                let bytes_read = from_serialized.and_inplace_serialized::<Portable>(&rhs.serialize::<Portable>());
                assert_eq!(bytes_read, NonZeroUsize::new(rhs.get_serialized_size_in_bytes::<Portable>()));
                from_serialized.internal_validate().unwrap();
                assert_eq!(from_serialized, res);

                lhs.and_inplace(rhs);
                assert_eq!(*lhs, res);
            }
            BitmapCompOperation::Or => {
                assert_eq!(lhs.or(lhs), *lhs);

                let res = lhs.or(rhs);
                res.internal_validate().unwrap();
                assert_eq!(res.cardinality(), lhs.or_cardinality(rhs));
                assert_eq!(res, Bitmap::fast_or(&[lhs, rhs]));
                assert_eq!(res, Bitmap::fast_or_heap(&[lhs, rhs]));

                let mut from_serialized = lhs.clone();
                let bytes_read = from_serialized.or_inplace_serialized::<Portable>(&rhs.serialize::<Portable>());
                assert_eq!(bytes_read, NonZeroUsize::new(rhs.get_serialized_size_in_bytes::<Portable>()));
                from_serialized.internal_validate().unwrap();
                assert_eq!(from_serialized, res);

                lhs.or_inplace(rhs);
                assert_eq!(*lhs, res);
            }
            BitmapCompOperation::Xor => {
                assert!(lhs.xor(lhs).is_empty());

                let res = lhs.xor(rhs);
                res.internal_validate().unwrap();
                assert_eq!(res.cardinality(), lhs.xor_cardinality(rhs));
                assert_eq!(res, Bitmap::fast_xor(&[lhs, rhs]));

                let mut from_serialized = lhs.clone();
                let bytes_read = from_serialized.xor_inplace_serialized::<Portable>(&rhs.serialize::<Portable>());
                assert_eq!(bytes_read, NonZeroUsize::new(rhs.get_serialized_size_in_bytes::<Portable>()));
                from_serialized.internal_validate().unwrap();
                assert_eq!(from_serialized, res);

                lhs.xor_inplace(rhs);
                assert_eq!(*lhs, res);
            }
            BitmapCompOperation::AndNot => {
                assert!(lhs.andnot(lhs).is_empty());

                let res = lhs.andnot(rhs);
                res.internal_validate().unwrap();
                assert_eq!(res.cardinality(), lhs.andnot_cardinality(rhs));

                let mut from_serialized = lhs.clone();
                let bytes_read = from_serialized.andnot_inplace_serialized::<Portable>(&rhs.serialize::<Portable>());
                assert_eq!(bytes_read, NonZeroUsize::new(rhs.get_serialized_size_in_bytes::<Portable>()));
                from_serialized.internal_validate().unwrap();
                assert_eq!(from_serialized, res);

                lhs.andnot_inplace(rhs);
                assert_eq!(*lhs, res);
            }
        }
        lhs.internal_validate().unwrap();
        rhs.internal_validate().unwrap();
    }
}
