//! Paginated queries like `createPaginatedResolver` of `@orion-js/paginated-mongodb`.

use std::borrow::Cow;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::{Mutex, PoisonError};

use async_graphql::{ID, Object, OutputType, TypeName};
use orionrs_core::{Error, Validator};
use orionrs_core::js::hash_object;
use orionrs_mongo::bson::{Document, doc};
use orionrs_mongo::mongodb::options::FindOptions;
use serde_json::{Map, Value, json};
use tokio::sync::OnceCell;

use crate::{BigInt, Patch};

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

    /// Adds the errors of these params to `validator`, in the order Orionjs lists them: call it
    /// before validating the query's other params, so all of them answer in one error.
    pub fn validate_into(&self, validator: &mut Validator) {
        validator.integer("page", Some(self.page)).min(1);
        validator.integer("limit", Some(self.limit)).min(0).max(200);
        if let Some(sort) = &self.sort {
            validator.string("sortBy", sort.by.as_deref()).one_of(&sort.allowed);
            validator.string("sortType", sort.kind.as_deref()).one_of(["asc", "desc"]);
        }
    }

    /// `Err(Error::Validation)` with the errors of these params, if any.
    pub fn validate(&self) -> Result<(), Error> {
        let mut validator = Validator::new();
        self.validate_into(&mut validator);
        validator.finish()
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

    /// [`Pagination::skip`], [`Pagination::limit`] and [`Pagination::sort_document`] as the
    /// options of the page's `find`: `collection.find(query).with_options(pagination.find_options())`.
    pub fn find_options(&self) -> FindOptions {
        let mut options = FindOptions::default();
        options.skip = Some(self.skip());
        options.limit = self.limit();
        options.sort = self.sort_document();
        options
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

    /// [`Pagination::params`] and the query's other params, which `patch` has as the request
    /// sent them: `paginated_id(None, user_id, &pagination.params_with(Patch::new().set("filter",
    /// &filter)))`.
    #[must_use]
    pub fn params_with(&self, patch: Patch) -> Map<String, Value> {
        let mut params = self.params();
        for (key, value) in patch.into_document() {
            params.insert(key, value.into_relaxed_extjson());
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

/// The name of a [`Paginated`] type: the `modelName` option of `createPaginatedResolver`, which
/// names the GraphQL type and goes in the `_id` hash ([`paginated_id`]).
///
/// ```
/// struct RequestList;
///
/// impl orionrs_graphql::PaginatedName for RequestList {
///     const MODEL_NAME: Option<&'static str> = Some("RequestListAtWebsite");
/// }
///
/// # struct Request;
/// // `Paginated<Request, RequestList>` is the `RequestListAtWebsite` type.
/// ```
pub trait PaginatedName {
    const MODEL_NAME: Option<&'static str>;
}

/// No `modelName`: the type is `Paginated{Model}`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultName;

impl PaginatedName for DefaultName {
    const MODEL_NAME: Option<&'static str> = None;
}

/// The result of a paginated query, the `Paginated{Model}` type of Orionjs, for items of type
/// `T`: `_id`, `totalCount`, `totalPages`, `hasNextPage`, `hasPreviousPage` and `items`. With a
/// `modelName`, `N` names it ([`PaginatedName`]); its `_id` is then
/// `paginated_id(N::MODEL_NAME, ...)`.
pub struct Paginated<T, N = DefaultName> {
    id: String,
    /// `None` when it couldn't be counted (a count that timed out), answered `null` like JS.
    count: Option<u64>,
    skip: u64,
    limit: Option<i64>,
    pending: Mutex<Option<ItemsFuture<T>>>,
    items: OnceCell<Vec<T>>,
    name: PhantomData<fn() -> N>,
}

impl<T, N> std::fmt::Debug for Paginated<T, N> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Paginated").field("id", &self.id).field("count", &self.count).finish_non_exhaustive()
    }
}

impl<T, N> Paginated<T, N> {
    /// `count` is the number of documents of all pages. `items` finds the page's documents (with
    /// [`Pagination::skip`], [`Pagination::limit`] and [`Pagination::sort_document`]); it runs
    /// only if the query selects `items`.
    pub fn new<F>(id: impl Into<String>, pagination: &Pagination, count: u64, items: F) -> Self
    where
        F: Future<Output = Result<Vec<T>, Error>> + Send + 'static,
    {
        Self::with_optional_count(id, pagination, Some(count), items)
    }

    /// [`Paginated::new`] for a count that may be missing (it timed out, or wasn't run):
    /// `totalCount` is `null`, `totalPages` 0 (1 without a limit), `hasNextPage` false and
    /// `hasPreviousPage` `null`, like `@orion-js/paginated-mongodb` with a `null` count.
    pub fn with_optional_count<F>(id: impl Into<String>, pagination: &Pagination, count: Option<u64>, items: F) -> Self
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
            name: PhantomData,
        }
    }
}

impl<T: OutputType, N: PaginatedName> TypeName for Paginated<T, N> {
    fn type_name() -> Cow<'static, str> {
        match N::MODEL_NAME {
            Some(name) => name.into(),
            None => format!("Paginated{}", T::type_name()).into(),
        }
    }
}

/// The fields are nullable, like every field of Orionjs schemas.
#[Object(name_type)]
impl<T: OutputType, N: PaginatedName + Send + Sync> Paginated<T, N> {
    #[graphql(name = "_id")]
    async fn id(&self) -> Option<ID> {
        Some(ID(self.id.clone()))
    }

    async fn total_count(&self) -> Option<BigInt> {
        self.count.map(|count| BigInt(i64::try_from(count).unwrap_or(i64::MAX)))
    }

    async fn total_pages(&self) -> Option<BigInt> {
        let Some(limit) = self.limit.and_then(|limit| u64::try_from(limit).ok()) else { return Some(BigInt(1)) };
        // `Math.ceil(null / limit)` is 0.
        let pages = self.count.unwrap_or(0).div_ceil(limit);
        Some(BigInt(i64::try_from(pages).unwrap_or(i64::MAX)))
    }

    async fn has_next_page(&self) -> Option<bool> {
        let Some(limit) = self.limit.and_then(|limit| u64::try_from(limit).ok()) else { return Some(false) };
        Some(self.skip + limit < self.count.unwrap_or(0))
    }

    /// `count && skip !== 0`: `null` without a count.
    async fn has_previous_page(&self) -> Option<bool> {
        self.count.map(|count| count != 0 && self.skip != 0)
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

#[cfg(test)]
mod tests {
    use async_graphql::MaybeUndefined;
    use serde_json::json;

    use async_graphql::TypeName;

    use super::{Paginated, PaginatedName, Pagination, paginated_id};
    use crate::{BigInt, Patch};

    struct RequestList;

    impl PaginatedName for RequestList {
        const MODEL_NAME: Option<&'static str> = Some("RequestListAtWebsite");
    }

    #[test]
    fn makes_the_options_of_the_page() {
        let pagination = Pagination::new(Some(BigInt(3)), Some(BigInt(10)))
            .sort(Some("name".into()), Some("asc".into()), &["name"], (None, None));
        let options = pagination.find_options();
        assert_eq!((options.skip, options.limit), (Some(20), Some(10)));
        assert_eq!(options.sort, Some(orionrs_mongo::bson::doc! {"name": 1}));
    }

    /// `modelName` names the type, like `createPaginatedResolver({modelName})`.
    #[test]
    fn names_the_type_like_orionjs() {
        assert_eq!(<Paginated<String> as TypeName>::type_name(), "PaginatedString");
        assert_eq!(<Paginated<String, RequestList> as TypeName>::type_name(), "RequestListAtWebsite");
    }

    /// Params the request didn't send are left out; `null` ones stay.
    #[test]
    fn adds_the_params_the_request_sent() {
        let pagination = Pagination::new(Some(BigInt(2)), None);
        let patch = Patch::new()
            .set("filter", &MaybeUndefined::Value(String::from("ana")))
            .set("ids", &MaybeUndefined::<Vec<String>>::Null)
            .set("weight", &MaybeUndefined::Value(2.0))
            .set("tags", &MaybeUndefined::<Vec<String>>::Undefined);
        let params = pagination.params_with(patch);
        let expected = json!({"page": 2, "limit": 20, "filter": "ana", "ids": null, "weight": 2});
        assert_eq!(serde_json::Value::Object(params.clone()), expected);
        assert_eq!(paginated_id(None, None, &params), paginated_id(None, None, expected.as_object().unwrap()));
    }
}
