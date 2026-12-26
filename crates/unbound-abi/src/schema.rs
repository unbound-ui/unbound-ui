pub const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
pub const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[inline]
#[must_use]
pub const fn hash_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
        i += 1;
    }
    hash
}

#[inline]
#[must_use]
pub const fn hash_str(hash: u64, s: &str) -> u64 {
    hash_bytes(hash, s.as_bytes())
}

#[inline]
#[must_use]
pub const fn hash_u64(hash: u64, v: u64) -> u64 {
    hash_bytes(hash, &v.to_le_bytes())
}

#[inline]
#[must_use]
pub const fn hash_field(hash: u64, name: &str, type_name: &str, offset: usize) -> u64 {
    let h = hash_str(hash, name);
    let h = hash_str(h, "\u{1f}");
    let h = hash_str(h, type_name);
    let h = hash_str(h, "\u{1f}");
    hash_u64(h, offset as u64)
}

#[inline]
#[must_use]
pub const fn hash_nested(hash: u64, nested: u64) -> u64 {
    hash_u64(hash, nested)
}

#[inline]
#[must_use]
pub const fn finish_hash(hash: u64) -> u64 {
    let mut h = hash;
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h
}

pub trait StateSchema {
    const SCHEMA_HASH: u64;
}

#[macro_export]
macro_rules! impl_schema_hash {
    ($ty:ty, $seed:expr, nested: [$($nested:ty),* $(,)?]
        $(, $name:literal, $tname:literal, $off:expr)* $(,)?) => {
        impl $crate::schema::StateSchema for $ty {
            const SCHEMA_HASH: u64 = {
                let h = $crate::schema::hash_u64($crate::schema::FNV_OFFSET_BASIS, $seed);
                $(
                    let h = $crate::schema::hash_nested(
                        h,
                        <$nested as $crate::schema::StateSchema>::SCHEMA_HASH,
                    );
                )*
                $(
                    let h = $crate::schema::hash_field(h, $name, $tname, $off);
                )*
                $crate::schema::finish_hash(h)
            };
        }
    };
    ($ty:ty, $seed:expr $(, $name:literal, $tname:literal, $off:expr)* $(,)?) => {
        impl $crate::schema::StateSchema for $ty {
            const SCHEMA_HASH: u64 = {
                let h = $crate::schema::hash_u64($crate::schema::FNV_OFFSET_BASIS, $seed);
                $(
                    let h = $crate::schema::hash_field(h, $name, $tname, $off);
                )*
                $crate::schema::finish_hash(h)
            };
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    struct A;
    struct B;
    impl_schema_hash!(A, 1, "x", "u32", 0, "y", "f32", 4);
    impl_schema_hash!(B, 1, "x", "u32", 0, "z", "f32", 4);

    #[test]
    fn known_fnv_value() {
        assert_eq!(hash_str(FNV_OFFSET_BASIS, "a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(hash_str(FNV_OFFSET_BASIS, "foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn field_rename_changes_hash() {
        assert_ne!(A::SCHEMA_HASH, B::SCHEMA_HASH);
    }

    #[test]
    fn hash_is_deterministic_across_calls() {
        assert_eq!(A::SCHEMA_HASH, A::SCHEMA_HASH);
        assert_ne!(A::SCHEMA_HASH, 0);
    }

    #[test]
    fn offset_change_changes_hash() {
        struct C;
        struct D;
        impl_schema_hash!(C, 7, "v", "u64", 0);
        impl_schema_hash!(D, 7, "v", "u64", 8);
        assert_ne!(C::SCHEMA_HASH, D::SCHEMA_HASH);
    }

    #[test]
    fn a_change_in_a_nested_type_changes_the_parent_hash() {
        struct Inner;
        struct Outer;
        impl_schema_hash!(Inner, 1, "x", "u32", 0);
        impl_schema_hash!(Outer, 2, nested: [Inner], "rows", "Vec<Inner>", 0);

        struct InnerMoved;
        struct OuterMoved;
        impl_schema_hash!(InnerMoved, 1, "x", "u32", 8);
        impl_schema_hash!(OuterMoved, 2, nested: [InnerMoved], "rows", "Vec<Inner>", 0);

        assert_ne!(
            Outer::SCHEMA_HASH,
            OuterMoved::SCHEMA_HASH,
            "the parent's fingerprint must follow the nested type's layout"
        );
    }

    #[test]
    fn the_nested_hash_is_order_sensitive() {
        struct Ab;
        struct Ba;
        impl_schema_hash!(Ab, 2, nested: [A, B], "v", "u32", 0);
        impl_schema_hash!(Ba, 2, nested: [B, A], "v", "u32", 0);
        assert_ne!(Ab::SCHEMA_HASH, Ba::SCHEMA_HASH);
    }
}
