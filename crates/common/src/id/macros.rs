//! The [`newtype_id!`] macro that generates strongly-typed identifier wrappers
//! around a [`Uuid`](uuid::Uuid).
//!
//! Each generated type is a distinct newtype, so passing a `UserId` where a
//! `WalletId` is expected is a compile error — the mixups a shared `Uuid`
//! everywhere would silently allow. Every identifier in the system is a UUID,
//! matching the `UUID PRIMARY KEY` columns in Postgres.

/// Generate a strongly-typed UUID newtype with the standard identifier surface:
/// `from_uuid`, `generate`, `as_uuid`, `Display`, `FromStr`, `serde`
/// (transparent, so it (de)serialises as a plain UUID string), and conversions
/// to and from [`Uuid`](uuid::Uuid).
///
/// ```ignore
/// newtype_id! {
///     /// Unique identifier for a user.
///     UserId
/// }
/// ```
macro_rules! newtype_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord,
            ::serde::Serialize, ::serde::Deserialize,
        )]
        #[serde(transparent)]
        // Under the `sqlx` feature the newtype binds transparently as its inner
 // UUID, so infra can pass it straight to `query!`.
        #[cfg_attr(feature = "sqlx", derive(::sqlx::Type))]
        #[cfg_attr(feature = "sqlx", sqlx(transparent))]
        pub struct $name(::uuid::Uuid);

        impl $name {
            #[doc = concat!("Wrap an existing UUID as a `", stringify!($name), "`.")]
            pub const fn from_uuid(id: ::uuid::Uuid) -> Self {
                Self(id)
            }

            #[doc = concat!("Generate a fresh random (v4) `", stringify!($name), "`.")]
            pub fn generate() -> Self {
                Self(::uuid::Uuid::new_v4())
            }

            #[doc = "The underlying UUID."]
            pub const fn as_uuid(&self) -> ::uuid::Uuid {
                self.0
            }
        }

        impl ::core::fmt::Display for $name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                ::core::fmt::Display::fmt(&self.0, f)
            }
        }

        impl ::core::str::FromStr for $name {
            type Err = $crate::id::IdParseError;

            fn from_str(s: &str) -> ::core::result::Result<Self, Self::Err> {
                match s.parse::<::uuid::Uuid>() {
                    ::core::result::Result::Ok(id) => ::core::result::Result::Ok(Self(id)),
                    ::core::result::Result::Err(_) => {
                        ::core::result::Result::Err($crate::id::IdParseError {
                            kind: stringify!($name),
                            value: s.to_owned(),
                        })
                    }
                }
            }
        }

        impl ::core::convert::From<::uuid::Uuid> for $name {
            fn from(id: ::uuid::Uuid) -> Self {
                Self(id)
            }
        }

        impl ::core::convert::From<$name> for ::uuid::Uuid {
            fn from(id: $name) -> Self {
                id.0
            }
        }
    };
}

pub(crate) use newtype_id;

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    newtype_id! {
        /// A test identifier, used only to exercise the macro.
        SampleId
    }

    newtype_id! {
        /// A second, distinct test identifier.
        OtherId
    }

    #[test]
    fn generate_produces_distinct_values() {
        assert_ne!(SampleId::generate(), SampleId::generate());
    }

    #[test]
    fn display_and_from_str_round_trip() {
        let id = SampleId::generate();
        let text = id.to_string();
        assert_eq!(SampleId::from_str(&text).unwrap(), id);
    }

    #[test]
    fn from_str_rejects_non_uuid() {
        let err = SampleId::from_str("not-a-uuid").unwrap_err();
        assert_eq!(err.kind, "SampleId");
        assert_eq!(err.value, "not-a-uuid");
    }

    #[test]
    fn serialises_transparently_as_a_uuid_string() {
        let uuid = uuid::Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef);
        let id = SampleId::from_uuid(uuid);
        assert_eq!(serde_json::to_string(&id).unwrap(), format!("\"{uuid}\""));
        let back: SampleId = serde_json::from_str(&format!("\"{uuid}\"")).unwrap();
        assert_eq!(back, id);
    }

    #[test]
    fn uuid_round_trips_through_conversions() {
        let uuid = uuid::Uuid::new_v4();
        let id = SampleId::from(uuid);
        assert_eq!(id.as_uuid(), uuid);
        assert_eq!(uuid::Uuid::from(id), uuid);
    }

    #[test]
    fn distinct_id_types_do_not_unify() {
        // This is a compile-time guarantee; the assertion just anchors the test.
        // `let _: SampleId = OtherId::generate();` would not compile.
        let _sample = SampleId::generate();
        let _other = OtherId::generate();
    }
}
