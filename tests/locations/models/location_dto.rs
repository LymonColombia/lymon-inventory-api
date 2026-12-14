use serde_json::json;

use lymon_inventory_api::{
    locations::models::{
        location::{Location, LocationInput, LocationKind},
        location_dto::{LocationTreeNode, UpsertLocationByRefRequest},
    },
    shared::ids::TenantId,
};

use crate::common::fixtures::location_input;

#[test]
fn external_ref_uses_type_in_json() {
    let body = json!({"kind": "SPACE", "name": "Hab 204",
                      "parentRef": {"source": "lyhost", "type": "hotel", "id": "7"}});
    let request: UpsertLocationByRefRequest = serde_json::from_value(body).unwrap();
    assert_eq!(request.parent_ref.unwrap().kind, "hotel");
}

#[test]
fn tree_nodes_flatten_the_location() {
    let input = LocationInput {
        kind: LocationKind::Site,
        subtype: Some("hotel".into()),
        name: "Hotel Sol".into(),
        ..location_input()
    };
    let hotel = Location::create(TenantId::new(), input, None).unwrap();
    let node = LocationTreeNode {
        location: hotel.into(),
        children: vec![],
    };
    let json = serde_json::to_value(node).unwrap();
    assert_eq!(
        (json["name"].as_str(), json["kind"].as_str()),
        (Some("Hotel Sol"), Some("SITE"))
    );
    assert!(json["children"].as_array().unwrap().is_empty());
}
