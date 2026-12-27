use crate::client::api::upload::get_part_size;

const MIB: i64 = 1024 * 1024;
const GIB: i64 = 1024 * MIB;

#[test]
fn default_part_size_changes_at_31_gib() {
    for size in [
        0,
        MIB,
        10 * MIB,
        20 * MIB,
        30 * MIB,
        10 * GIB,
        30 * GIB,
        31 * GIB - 1,
    ] {
        assert_eq!(get_part_size(size, 0), 100 * MIB, "size={size}");
    }
    for size in [31 * GIB, 100 * GIB] {
        assert_eq!(get_part_size(size, 0), 512 * MIB, "size={size}");
    }
}

#[test]
fn custom_part_size_overrides_both_defaults() {
    for (size, custom) in [
        (1000, 512 * MIB),
        (1024, MIB),
        (GIB, 50 * MIB),
        (100 * GIB, 256 * MIB),
    ] {
        assert_eq!(get_part_size(size, custom), custom, "size={size}");
    }
}
