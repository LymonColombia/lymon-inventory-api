/// Declares an enum stored as `text` in Postgres, with `as_str`, `parse` and JSON support.
macro_rules! text_enum {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }

            pub fn parse(value: &str) -> Result<Self, $crate::shared::error::DomainError> {
                match value {
                    $($text => Ok(Self::$variant),)+
                    other => Err($crate::shared::error::DomainError::UnknownValue {
                        what: stringify!($name),
                        value: other.to_string(),
                    }),
                }
            }
        }

        // JSON uses the same text as the database, e.g. "CONSUMABLE".
        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
                Self::parse(&value).map_err(|_| {
                    serde::de::Error::custom(format!(
                        "unknown value {value:?}, expected one of {}",
                        [$($text),+].join(", ")
                    ))
                })
            }
        }
    };
}

pub(crate) use text_enum;
