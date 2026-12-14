use crate::shared::text_enum::text_enum;

text_enum!(MovementType {
    In => "IN",
    Out => "OUT",
    Transfer => "TRANSFER",
    Adjustment => "ADJUSTMENT",
    Sale => "SALE",
    InternalUse => "INTERNAL_USE",
});
