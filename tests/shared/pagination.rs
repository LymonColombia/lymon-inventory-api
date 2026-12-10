use axum::{extract::Query, http::Uri};
use serde::Deserialize;
use serde_json::json;

use lymon_inventory_api::shared::pagination::{MAX_LIMIT, Page, PageParams};

fn params(page: Option<u32>, limit: Option<u32>) -> PageParams {
    PageParams { page, limit }
}

#[test]
fn defaults_to_first_page_of_twenty() {
    let request = PageParams::default().resolve().unwrap();
    assert_eq!(request.page(), 1);
    assert_eq!(request.limit(), 20);
    assert_eq!(request.offset(), 0);
}

#[test]
fn offset_skips_earlier_pages() {
    let request = params(Some(3), Some(25)).resolve().unwrap();
    assert_eq!(request.offset(), 50);
}

#[test]
fn rejects_page_zero_and_bad_limits() {
    assert!(params(Some(0), None).resolve().is_err());
    assert!(params(None, Some(0)).resolve().is_err());
    assert!(params(None, Some(101)).resolve().is_err());
    assert!(params(None, Some(100)).resolve().is_ok());
}

#[test]
fn offset_does_not_overflow_on_the_last_page() {
    let request = params(Some(u32::MAX), Some(MAX_LIMIT)).resolve().unwrap();
    assert_eq!(request.offset(), i64::from(u32::MAX - 1) * 100);
}

#[test]
fn counts_total_pages() {
    let request = params(None, Some(20)).resolve().unwrap();
    assert_eq!(Page::new(vec![1], request, 0).pagination.total_pages, 0);
    assert_eq!(Page::new(vec![1], request, 20).pagination.total_pages, 1);
    assert_eq!(Page::new(vec![1], request, 41).pagination.total_pages, 3);
}

#[test]
fn serializes_in_the_envelope_shape() {
    let request = params(Some(2), Some(10)).resolve().unwrap();
    let page = Page::new(vec!["a"], request, 11).map(str::to_uppercase);
    assert_eq!(
        serde_json::to_value(page).unwrap(),
        json!({
            "items": ["A"],
            "pagination": {"page": 2, "limit": 10, "total": 11, "totalPages": 2}
        })
    );
}

#[derive(Debug, Deserialize)]
struct Filter {
    q: Option<String>,
}

#[test]
fn reads_alongside_a_filter_from_one_query_string() {
    let uri: Uri = "/v1/categories?q=agua&page=2&limit=5".parse().unwrap();
    let Query(filter) = Query::<Filter>::try_from_uri(&uri).unwrap();
    let Query(page) = Query::<PageParams>::try_from_uri(&uri).unwrap();
    assert_eq!(filter.q.as_deref(), Some("agua"));
    assert_eq!(page, params(Some(2), Some(5)));
}

#[test]
fn a_non_number_is_rejected() {
    let uri: Uri = "/v1/categories?page=two".parse().unwrap();
    assert!(Query::<PageParams>::try_from_uri(&uri).is_err());
}
