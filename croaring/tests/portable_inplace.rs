//! In-place operations with a bitmap in the portable serialized format

use croaring::{Bitmap, Bitmap64, Portable};
use proptest::prelude::*;
use std::num::NonZeroUsize;

fn init() {
    #[cfg(feature = "alloc")]
    {
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| unsafe { croaring::configure_rust_alloc() });
    }
}

/// The values of a container, in a form which leads to an array, a bitset, or a run container
#[derive(Debug, Clone)]
enum Container {
    Values(Vec<u16>),
    Step { start: u16, step: u16 },
    Ranges(Vec<(u16, u16)>),
}

fn container() -> impl Strategy<Value = Container> {
    prop_oneof![
        prop::collection::vec(any::<u16>(), 1..200).prop_map(Container::Values),
        (any::<u16>(), 1..20u16).prop_map(|(start, step)| Container::Step { start, step }),
        prop::collection::vec((any::<u16>(), any::<u16>()), 1..5).prop_map(Container::Ranges),
        Just(Container::Ranges(vec![(0, u16::MAX)])),
    ]
}

macro_rules! portable_inplace_tests {
    ($module:ident, $bitmap:ident, $int:ty, $keys:expr) => {
        mod $module {
            use super::*;

            type SerializedOp = fn(&mut $bitmap, &[u8]) -> Option<NonZeroUsize>;
            type Op = fn(&mut $bitmap, &$bitmap);

            const OPS: [(&str, SerializedOp, Op); 4] = [
                (
                    "and",
                    $bitmap::and_inplace_serialized::<Portable>,
                    $bitmap::and_inplace,
                ),
                (
                    "or",
                    $bitmap::or_inplace_serialized::<Portable>,
                    $bitmap::or_inplace,
                ),
                (
                    "xor",
                    $bitmap::xor_inplace_serialized::<Portable>,
                    $bitmap::xor_inplace,
                ),
                (
                    "andnot",
                    $bitmap::andnot_inplace_serialized::<Portable>,
                    $bitmap::andnot_inplace,
                ),
            ];

            const KEYS: &[$int] = &$keys;

            fn portable_bytes(bitmap: &$bitmap) -> Vec<u8> {
                let mut bytes = vec![0; bitmap.get_serialized_size_in_bytes::<Portable>()];
                bitmap.try_serialize_into::<Portable>(&mut bytes).unwrap();
                bytes
            }

            fn add_container(bitmap: &mut $bitmap, key: $int, container: &Container) {
                let base = key << 16;
                match container {
                    Container::Values(values) => {
                        for &value in values {
                            bitmap.add(base | <$int>::from(value));
                        }
                    }
                    Container::Step { start, step } => {
                        for value in (*start..=u16::MAX).step_by(usize::from(*step)) {
                            bitmap.add(base | <$int>::from(value));
                        }
                    }
                    Container::Ranges(ranges) => {
                        for &(a, b) in ranges {
                            let (start, end) = (<$int>::from(a.min(b)), <$int>::from(a.max(b)));
                            bitmap.add_range(base | start..=base | end);
                        }
                    }
                }
            }

            fn bitmap() -> impl Strategy<Value = $bitmap> {
                let containers =
                    prop::collection::vec((prop::sample::select(KEYS), container()), 0..5);
                (containers, any::<bool>()).prop_map(|(containers, run_optimize)| {
                    let mut bitmap = $bitmap::new();
                    for (key, container) in &containers {
                        add_container(&mut bitmap, *key, container);
                    }
                    if run_optimize {
                        bitmap.run_optimize();
                    } else {
                        bitmap.remove_run_compression();
                    }
                    bitmap
                })
            }

            /// Check that each operation gives the same result as deserializing `data` first
            ///
            /// Returns true if `data` is valid
            #[track_caller]
            fn check(lhs: &$bitmap, data: &[u8]) -> bool {
                let rhs = $bitmap::try_deserialize::<Portable>(data);
                for (name, serialized_op, op) in OPS {
                    let mut actual = lhs.clone();
                    let mut expected = lhs.clone();
                    let bytes_read = serialized_op(&mut actual, data);
                    assert_eq!(bytes_read.is_some(), rhs.is_some(), "{name}");
                    if let Some(rhs) = &rhs {
                        op(&mut expected, rhs);
                        assert!(bytes_read.unwrap().get() <= data.len(), "{name}");
                    }
                    actual.internal_validate().unwrap();
                    assert_eq!(actual, expected, "{name}");
                }
                rhs.is_some()
            }

            /// Bitmaps with each combination of containers (including none) for the first two keys
            fn combinations() -> Vec<$bitmap> {
                let containers = [
                    None,
                    Some(Container::Values(vec![0, 1, 5, 1000, 40_000, 65_535])),
                    Some(Container::Step { start: 1, step: 3 }),
                    Some(Container::Ranges(vec![(0, 10), (900, 45_000)])),
                    Some(Container::Ranges(vec![(0, u16::MAX)])),
                ];
                let mut bitmaps = Vec::new();
                for first in &containers {
                    for second in &containers {
                        let mut bitmap = $bitmap::new();
                        for (key, container) in KEYS.iter().zip([first, second]) {
                            if let Some(container) = container {
                                add_container(&mut bitmap, *key, container);
                            }
                        }
                        bitmap.run_optimize();
                        bitmaps.push(bitmap);
                    }
                }
                bitmaps
            }

            #[test]
            fn container_combinations() {
                init();
                let bitmaps = combinations();
                for rhs in &bitmaps {
                    let data = portable_bytes(rhs);
                    for lhs in &bitmaps {
                        assert!(check(lhs, &data));
                    }
                }
            }

            #[test]
            fn any_alignment_and_trailing_bytes() {
                init();
                let bitmaps = combinations();
                let lhs = &bitmaps[7];
                for rhs in &bitmaps {
                    let data = portable_bytes(rhs);
                    for offset in 0..16 {
                        let mut buffer = vec![0xFF; offset];
                        buffer.extend_from_slice(&data);
                        buffer.extend_from_slice(&[0xFF; 5]);
                        assert!(check(lhs, &buffer[offset..]));
                        for (name, serialized_op, _) in OPS {
                            let bytes_read = serialized_op(&mut lhs.clone(), &buffer[offset..]);
                            assert_eq!(bytes_read, NonZeroUsize::new(data.len()), "{name}");
                        }
                    }
                }
            }

            #[test]
            fn truncated() {
                init();
                let bitmaps = combinations();
                let lhs = &bitmaps[7];
                for rhs in &bitmaps {
                    let data = portable_bytes(rhs);
                    // All the lengths which end in or close to the headers, some of the others
                    let lengths = (0..data.len().min(100)).chain((100..data.len()).step_by(997));
                    for len in lengths.chain([data.len() - 1]) {
                        // Copy, so that reading past the end can be detected by a sanitizer
                        let truncated = data[..len].to_vec();
                        assert!(!check(lhs, &truncated), "length {len}");
                    }
                }
            }

            #[test]
            fn unsorted_array() {
                init();
                let lhs = $bitmap::of(&[1, 2, 3]);
                let mut data = portable_bytes(&$bitmap::of(&[1, 2]));
                assert!(check(&lhs, &data));
                let len = data.len();
                data[len - 4..].rotate_left(2);
                assert!(!check(&lhs, &data));
            }

            #[test]
            fn from_itself() {
                init();
                for bitmap in combinations() {
                    assert!(check(&bitmap, &portable_bytes(&bitmap)));
                }
            }

            proptest! {
                #[test]
                fn matches_deserialize(lhs in bitmap(), rhs in bitmap()) {
                    init();
                    prop_assert!(check(&lhs, &portable_bytes(&rhs)));
                }

                #[test]
                fn corrupted(
                    lhs in bitmap(),
                    rhs in bitmap(),
                    // Prefer the beginning, where the headers are
                    changes in prop::collection::vec(
                        (prop_oneof![0..64usize, any::<usize>()], any::<u8>()),
                        1..4,
                    ),
                ) {
                    init();
                    let mut data = portable_bytes(&rhs);
                    let len = data.len();
                    for (index, value) in changes {
                        data[index % len] = value;
                    }
                    // This is either valid or not, as long as it matches `try_deserialize`
                    check(&lhs, &data);
                }
            }
        }
    };
}

portable_inplace_tests!(bitmap, Bitmap, u32, [0, 1, 2, 0x7FFF, 0xFFFF]);
portable_inplace_tests!(
    bitmap64,
    Bitmap64,
    u64,
    [0, 1, 0x1_0000, 0x1234_0000_0001, 0xFFFF_FFFF_FFFF]
);
