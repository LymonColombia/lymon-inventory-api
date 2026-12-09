use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! id_type {
    ($($name:ident),* $(,)?) => {$(
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub Uuid);
        impl $name {
            pub fn new() -> Self { Self(Uuid::now_v7()) }
        }
        impl Default for $name {
            fn default() -> Self { Self::new() }
        }
    )*};
}

id_type!(
    TenantId,
    CategoryId,
    SupplierId,
    ItemId,
    LocationId,
    OperationId,
    MovementId,
    StockTemplateId,
    CountId,
    OutboxEventId
);
