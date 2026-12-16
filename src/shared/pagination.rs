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
            return Err(DomainError::invalid("page must be 1 or more"));
        }
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(DomainError::invalid(format!(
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
