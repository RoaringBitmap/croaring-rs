#![no_main]

use croaring::{Bitmap, Bitmap64, Native, Portable};
use libfuzzer_sys::fuzz_target;
use libfuzzer_sys::arbitrary::{self, Arbitrary};
use std::num::NonZeroUsize;

fn check_bitmap<D: croaring::bitmap::Deserializer>(input: &[u8]) {
    let bitmap = Bitmap::try_deserialize::<D>(input);
    if let Some(mut bitmap) = bitmap {
        bitmap.internal_validate().unwrap();

        let unsafe_version = unsafe { D::try_deserialize_unchecked(input) };
        assert_eq!(
            bitmap,
            unsafe_version,
            "Unsafe doesn't match safe {}",
            std::any::type_name::<D>()
        );

        let start_cardinality = bitmap.cardinality();
        let mut new_cardinality = start_cardinality;
        for i in 100..1000 {
            if !bitmap.contains(i) {
                bitmap.add(i);
                new_cardinality += 1;
            }
        }
        assert_eq!(
            new_cardinality,
            bitmap.cardinality(),
            "Cardinality mismatch in {}",
            std::any::type_name::<D>()
        );
    }
}

fn check_bitmap64<D: croaring::bitmap64::Deserializer>(input: &[u8]) {
    let bitmap = Bitmap64::try_deserialize::<D>(input);
    if let Some(mut bitmap) = bitmap {
        bitmap.internal_validate().unwrap();

        let unsafe_version = unsafe { D::try_deserialize_unchecked(input) };
        assert_eq!(
            bitmap,
            unsafe_version,
            "Unsafe doesn't match safe {}",
            std::any::type_name::<D>()
        );

        let start_cardinality = bitmap.cardinality();
        let mut new_cardinality = start_cardinality;
        for i in 100..1000 {
            if !bitmap.contains(i) {
                bitmap.add(i);
                new_cardinality += 1;
            }
        }
        assert_eq!(
            new_cardinality,
            bitmap.cardinality(),
            "Cardinality mismatch in {}",
            std::any::type_name::<D>()
        );
    }
}

/// Check that the in-place operations with a serialized bitmap accept the same inputs as
/// `try_deserialize`, give the same results, and do not change the bitmap on invalid input
macro_rules! check_portable_inplace {
    ($bitmap:ident, $input:expr) => {{
        let input: &[u8] = $input;
        let rhs = $bitmap::try_deserialize::<Portable>(input);
        let mut lhs = $bitmap::from_range(100..70_000);
        lhs.add(200_000);
        let ops: [(fn(&mut $bitmap, &[u8]) -> Option<NonZeroUsize>, fn(&mut $bitmap, &$bitmap)); 4] = [
            ($bitmap::and_inplace_serialized::<Portable>, $bitmap::and_inplace),
            ($bitmap::or_inplace_serialized::<Portable>, $bitmap::or_inplace),
            ($bitmap::xor_inplace_serialized::<Portable>, $bitmap::xor_inplace),
            ($bitmap::andnot_inplace_serialized::<Portable>, $bitmap::andnot_inplace),
        ];
        for (serialized_op, op) in ops {
            let mut actual = lhs.clone();
            let mut expected = lhs.clone();
            let bytes_read = serialized_op(&mut actual, input);
            assert_eq!(bytes_read.is_some(), rhs.is_some());
            assert!(bytes_read.is_none_or(|n| n.get() <= input.len()));
            if let Some(rhs) = &rhs {
                op(&mut expected, rhs);
            }
            actual.internal_validate().unwrap();
            assert_eq!(actual, expected);
        }
    }};
}

#[derive(Arbitrary, Debug)]
enum BitmapType {
    Portable32,
    Native32,
    Portable64,
}

fuzz_target!(|input: (BitmapType, &[u8])| {
    let (ty, input) = input;
    match ty {
        BitmapType::Portable32 => {
            check_bitmap::<Portable>(input);
            check_portable_inplace!(Bitmap, input);
        }
        BitmapType::Native32 => check_bitmap::<Native>(input),
        BitmapType::Portable64 => {
            check_bitmap64::<Portable>(input);
            check_portable_inplace!(Bitmap64, input);
        }
    }
});
