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

fn with_email(email: &str) -> Result<Supplier, impl std::fmt::Debug> {
    let input = SupplierInput {
        contact_email: email.into(),
        ..input()
    };
    Supplier::create(TenantId::new(), input)
}

#[test]
fn accepts_common_email_forms() {
    for email in [
        "sales@acme.co",
        "first.last+orders@mail.acme.com.co",
        "o'brien@acme-group.co",
        "compras@acmé.co",
    ] {
        assert!(with_email(email).is_ok(), "{email}");
    }
}

#[test]
fn rejects_malformed_emails() {
    for email in [
        "acme.co",
        "sales team@acme.co",
        "sales@acme .co",
        "sales@acme",
        "@acme.co",
        "sales@",
        "a@b@acme.co",
        ".sales@acme.co",
        "sales..team@acme.co",
        "sales@-acme.co",
        "sales@acme..co",
        "sales@acme.co.",
    ] {
        assert!(with_email(email).is_err(), "{email}");
    }
    let long_local = format!("{}@acme.co", "a".repeat(65));
    assert!(with_email(&long_local).is_err());
}

#[test]
fn update_checks_the_email_too() {
    let mut supplier = Supplier::create(TenantId::new(), input()).unwrap();
    let bad = SupplierInput {
        contact_email: "sales team@acme.co".into(),
        ..input()
    };
    assert!(supplier.update(bad).is_err());
    assert_eq!(supplier.contact_email, "sales@acme.co");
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
