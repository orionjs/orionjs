//! Paginated queries like `createPaginatedResolver` of `@orion-js/paginated-mongodb`.

use std::borrow::Cow;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, PoisonError};

use async_graphql::{ID, Object, OutputType, TypeName};
use orionrs_core::Error;
use orionrs_core::js::hash_object;
use orionrs_mongo::bson::{Document, doc};
use serde_json::{Map, Value, json};
use tokio::sync::OnceCell;

use crate::BigInt;

/// The params every paginated query has: `page` (default 1, at least 1) and `limit` (default
/// 20, from 0 to 200; 0 is no limit), and with [`Pagination::sort`], `sortBy` and `sortType`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pagination {
    page: i64,
    limit: i64,
    sort: Option<Sort>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Sort {
    allowed: Vec<String>,
    by: Option<String>,
    kind: Option<String>,
}

impl Pagination {
    /// The `page` and `limit` arguments, with their defaults.
    pub fn new(page: Option<BigInt>, limit: Option<BigInt>) -> Self {
        Self { page: page.map_or(1, |page| page.0), limit: limit.map_or(20, |limit| limit.0), sort: None }
    }

    /// The `sortBy` and `sortType` arguments, which a query with `allowedSorts` has, with
    /// `defaultSortBy` and `defaultSortType`.
    pub fn sort(
        mut self,
        sort_by: Option<String>,
        sort_type: Option<String>,
        allowed: &[&str],
        defaults: (Option<&str>, Option<&str>),
    ) -> Self {
        let (default_by, default_kind) = defaults;
        self.sort = Some(Sort {
            allowed: allowed.iter().map(ToString::to_string).collect(),
            by: sort_by.or_else(|| default_by.map(String::from)),
            kind: sort_type.or_else(|| default_kind.map(String::from)),
        });
        self
    }

    /// The validation errors of these params, in the order Orionjs lists them. Put the errors
    /// of the query's other params after them, in one `Error::validation`.
    pub fn validation_errors(&self) -> Vec<(String, String)> {
        let mut errors = Vec::new();
        if self.page < 1 {
            errors.push(("page".to_string(), "numberTooSmall".to_string()));
        }
        if self.limit < 0 {
            errors.push(("limit".to_string(), "numberTooSmall".to_string()));
        } else if self.limit > 200 {
            errors.push(("limit".to_string(), "numberTooBig".to_string()));
        }
        if let Some(sort) = &self.sort {
            if sort.by.as_ref().is_some_and(|by| !sort.allowed.contains(by)) {
                errors.push(("sortBy".to_string(), "notAnAllowedValue".to_string()));
            }
            if sort.kind.as_deref().is_some_and(|kind| kind != "asc" && kind != "desc") {
                errors.push(("sortType".to_string(), "notAnAllowedValue".to_string()));
            }
        }
        errors
    }

    /// `Err(Error::Validation)` with [`Pagination::validation_errors`], if any.
    pub fn validate(&self) -> Result<(), Error> {
        let errors = self.validation_errors();
        if errors.is_empty() { Ok(()) } else { Err(Error::validation(errors)) }
    }

    /// The documents before the page: `limit * (page - 1)`.
    pub fn skip(&self) -> u64 {
        u64::try_from(self.limit.saturating_mul(self.page.saturating_sub(1))).unwrap_or(0)
    }

    /// The page size, `None` for a `limit` of 0.
    pub fn limit(&self) -> Option<i64> {
        (self.limit != 0).then_some(self.limit)
    }

    /// The MongoDB sort, when `sortBy` and `sortType` are set: `{sortBy: 1}` for `asc`, `-1`
    /// for `desc`.
    pub fn sort_document(&self) -> Option<Document> {
        let sort = self.sort.as_ref()?;
        let (by, kind) = (sort.by.as_deref()?, sort.kind.as_deref()?);
        Some(doc! {by: if kind == "asc" { 1 } else { -1 }})
    }

    /// These params as the resolver got them, for [`paginated_id`]: add the query's other
    /// params, leaving out the ones the request didn't send.
    pub fn params(&self) -> Map<String, Value> {
        let mut params = Map::new();
        params.insert("page".into(), self.page.into());
        params.insert("limit".into(), self.limit.into());
        if let Some(sort) = &self.sort {
            if let Some(by) = &sort.by {
                params.insert("sortBy".into(), by.clone().into());
            }
            if let Some(kind) = &sort.kind {
                params.insert("sortType".into(), kind.clone().into());
            }
        }
        params
    }
}

/// The `_id` of a paginated result in Orionjs: `hashObject({modelName, userId, params})`.
/// `model_name` is the `modelName` option of the JS resolver, usually `None`.
pub fn paginated_id(model_name: Option<&str>, user_id: Option<&str>, params: &Map<String, Value>) -> String {
    hash_object(&json!({"modelName": model_name, "userId": user_id, "params": params}))
}

type ItemsFuture<T> = Pin<Box<dyn Future<Output = Result<Vec<T>, Error>> + Send>>;

/// The result of a paginated query, the `Paginated{Model}` type of Orionjs, for items of type
/// `T`: `_id`, `totalCount`, `totalPages`, `hasNextPage`, `hasPreviousPage` and `items`.
pub struct Paginated<T> {
    id: String,
    count: u64,
    skip: u64,
    limit: Option<i64>,
    pending: Mutex<Option<ItemsFuture<T>>>,
    items: OnceCell<Vec<T>>,
}

impl<T> std::fmt::Debug for Paginated<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Paginated").field("id", &self.id).field("count", &self.count).finish_non_exhaustive()
    }
}

impl<T> Paginated<T> {
    /// `count` is the number of documents of all pages. `items` finds the page's documents (with
    /// [`Pagination::skip`], [`Pagination::limit`] and [`Pagination::sort_document`]); it runs
    /// only if the query selects `items`.
    pub fn new<F>(id: impl Into<String>, pagination: &Pagination, count: u64, items: F) -> Self
    where
        F: Future<Output = Result<Vec<T>, Error>> + Send + 'static,
    {
        Self {
            id: id.into(),
            count,
            skip: pagination.skip(),
            limit: pagination.limit(),
            pending: Mutex::new(Some(Box::pin(items))),
            items: OnceCell::new(),
        }
    }
}

impl<T: OutputType> TypeName for Paginated<T> {
    fn type_name() -> Cow<'static, str> {
        format!("Paginated{}", T::type_name()).into()
    }
}

/// The fields are nullable, like every field of Orionjs schemas.
#[Object(name_type)]
impl<T: OutputType> Paginated<T> {
    #[graphql(name = "_id")]
    async fn id(&self) -> Option<ID> {
        Some(ID(self.id.clone()))
    }

    async fn total_count(&self) -> Option<BigInt> {
        Some(BigInt(i64::try_from(self.count).unwrap_or(i64::MAX)))
    }

    async fn total_pages(&self) -> Option<BigInt> {
        let Some(limit) = self.limit.and_then(|limit| u64::try_from(limit).ok()) else { return Some(BigInt(1)) };
        Some(BigInt(i64::try_from(self.count.div_ceil(limit)).unwrap_or(i64::MAX)))
    }

    async fn has_next_page(&self) -> Option<bool> {
        let Some(limit) = self.limit.and_then(|limit| u64::try_from(limit).ok()) else { return Some(false) };
        Some(self.skip + limit < self.count)
    }

    async fn has_previous_page(&self) -> Option<bool> {
        Some(self.count != 0 && self.skip != 0)
    }

    async fn items(&self) -> Result<Option<Vec<Option<&T>>>, Error> {
        let items = self
            .items
            .get_or_try_init(|| async {
                let pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner).take();
                match pending {
                    Some(items) => items.await,
                    None => Err(Error::internal("The items of the page failed")),
                }
            })
            .await?;
        Ok(Some(items.iter().map(Some).collect()))
    }
}
