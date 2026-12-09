//! Paging for every list endpoint.
//!
//! Handlers read paging with its own extractor, next to the endpoint's filters:
//! `Query(filter): Query<ListItemsQuery>, Query(page): Query<PageParams>`.
//! Both read the same query string and each takes only its own fields.
//! Don't embed `PageParams` with `#[serde(flatten)]`: flattened query values
//! arrive as strings and the numbers fail to parse.

use serde::{Deserialize, Serialize};

use super::error::DomainError;

pub const DEFAULT_LIMIT: u32 = 20;
pub const MAX_LIMIT: u32 = 100;

/// `?page=2&limit=20`, as the client sent it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct PageParams {
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

impl PageParams {
    /// Applies the defaults and rejects a page below 1 or a limit outside 1..=100.
    pub fn resolve(self) -> Result<PageRequest, DomainError> {
        let page = self.page.unwrap_or(1);
        let limit = self.limit.unwrap_or(DEFAULT_LIMIT);
        if page < 1 {
            return Err(DomainError::rule("page must be 1 or more"));
        }
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(DomainError::rule(format!(
                "limit must be between 1 and {MAX_LIMIT}"
            )));
        }
        Ok(PageRequest { page, limit })
    }
}

/// A checked page, ready for `LIMIT` and `OFFSET`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRequest {
    page: u32,
    limit: u32,
}

impl PageRequest {
    pub fn page(&self) -> u32 {
        self.page
    }

    /// For `LIMIT`. Postgres takes it as `bigint`.
    pub fn limit(&self) -> i64 {
        i64::from(self.limit)
    }

    /// For `OFFSET`. Postgres takes it as `bigint`.
    pub fn offset(&self) -> i64 {
        i64::from(self.page - 1) * i64::from(self.limit)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pagination {
    pub page: u32,
    pub limit: u32,
    pub total: u64,
    pub total_pages: u64,
}

/// The `data` of a list response: `{items, pagination: {page, limit, total, totalPages}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub pagination: Pagination,
}

impl<T> Page<T> {
    /// `total` is the row count before `LIMIT`, usually `COUNT(*) OVER ()` or a separate count.
    pub fn new(items: Vec<T>, request: PageRequest, total: u64) -> Self {
        let limit = u64::from(request.limit);
        Self {
            items,
            pagination: Pagination {
                page: request.page,
                limit: request.limit,
                total,
                total_pages: total.div_ceil(limit),
            },
        }
    }

    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(f).collect(),
            pagination: self.pagination,
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::extract::Query;
    use axum::http::Uri;
    use serde_json::json;

    use super::*;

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
}
