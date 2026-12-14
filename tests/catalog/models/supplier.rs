use lymon_inventory_api::{
    catalog::models::supplier::{Supplier, SupplierInput},
    shared::ids::TenantId,
};

fn input() -> SupplierInput {
    SupplierInput {
        name: "Acme".into(),
        contact_email: " Sales@Acme.CO ".into(),
        contact_phone: "300".into(),
        country: "CO".into(),
        city: "Medellín".into(),
        nit: "900-a".into(),
    }
}

#[test]
fn normalizes_email_and_nit() {
    let supplier = Supplier::create(TenantId::new(), input()).unwrap();
    assert_eq!(supplier.contact_email, "sales@acme.co");
    assert_eq!(supplier.nit, "900-A");
}

#[test]
fn rejects_a_bad_email() {
    let bad = SupplierInput {
        contact_email: "acme.co".into(),
        ..input()
    };
    assert!(Supplier::create(TenantId::new(), bad).is_err());
}

#[test]
fn the_nit_length_limit_applies_after_uppercasing() {
    // 26 characters, 52 once "ß" becomes "SS": over the 50 the column allows.
    let bad = SupplierInput {
        nit: "ß".repeat(26),
        ..input()
    };
    assert!(Supplier::create(TenantId::new(), bad).is_err());
}
