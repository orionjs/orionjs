//! The `params` query of `@orion-js/graphql`, which `AutoForm` reads to build the form of a
//! query or mutation.

use async_graphql::{Context, ID, Json, Object, SimpleObject};
use orionrs_core::Error;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A query or mutation as the `params` query describes it. (De)serializes as JS answers
/// `params`: `{name, mutation, params, result, basicResultQuery}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolverInfo {
    name: String,
    mutation: bool,
    params: Value,
    result: Option<String>,
    #[serde(default)]
    basic_result_query: String,
}

impl ResolverInfo {
    /// A query. `params` is the Orionjs schema of its arguments as `params` answers it in JS:
    /// `{"url": {"type": "string", "label": "URL", "__graphQLType": "String"}}`.
    pub fn query(name: impl Into<String>, params: Value) -> Self {
        Self { name: name.into(), mutation: false, params, result: None, basic_result_query: String::new() }
    }

    pub fn mutation(name: impl Into<String>, params: Value) -> Self {
        Self { mutation: true, ..Self::query(name, params) }
    }

    /// The model the resolver returns and the fields `AutoForm` asks for after running it:
    /// `("Link", "{ _id identifier url }")`.
    pub fn returns(mut self, result: impl Into<String>, basic_result_query: impl Into<String>) -> Self {
        self.result = Some(result.into());
        self.basic_result_query = basic_result_query.into();
        self
    }
}

/// The resolvers the `params` query describes. Add it to the schema's data:
/// `Schema::build(...).data(Params::new().resolver(...))`. It describes itself too.
#[derive(Debug, Clone)]
pub struct Params {
    resolvers: Vec<ResolverInfo>,
}

impl Default for Params {
    fn default() -> Self {
        Self::new()
    }
}

impl Params {
    pub fn new() -> Self {
        let params = json!({
            "name": {"type": "ID", "__graphQLType": "ID"},
            "mutation": {"type": "boolean", "__graphQLType": "Boolean"},
        });
        let own = ResolverInfo::query("params", params).returns("ResolverParams", "{ name params result basicResultQuery }");
        Self { resolvers: vec![own] }
    }

    pub fn resolver(mut self, resolver: ResolverInfo) -> Self {
        self.resolvers.retain(|existing| existing.name != resolver.name);
        self.resolvers.push(resolver);
        self
    }

    /// Adds the resolvers of `json`, a list of [`ResolverInfo`]: what the JS resolvers of a
    /// service answer to `params`, saved as JSON.
    pub fn with_json(self, json: &str) -> Result<Self, serde_json::Error> {
        let resolvers: Vec<ResolverInfo> = serde_json::from_str(json)?;
        Ok(resolvers.into_iter().fold(self, Self::resolver))
    }

    fn describe(&self, name: Option<ID>, mutation: Option<bool>) -> Result<ResolverParams, Error> {
        let name = name.map(|name| name.0.trim().to_string()).filter(|name| !name.is_empty());
        let (Some(name), Some(mutation)) = (&name, mutation) else {
            let missing = [("name", name.is_none()), ("mutation", mutation.is_none())];
            return Err(Error::validation(missing.into_iter().filter(|(_, missing)| *missing).map(|(key, _)| (key, "required"))));
        };
        let kind = if mutation { "Mutation" } else { "Query" };
        let resolver = self
            .resolvers
            .iter()
            .find(|resolver| &resolver.name == name)
            .ok_or_else(|| Error::user("notFound", format!("{kind} named \"{name}\" not found")))?;
        if resolver.mutation != mutation {
            let not = if mutation { "not" } else { "" };
            return Err(Error::user("incorrectType", format!("\"{name}\" is {not} a mutation")));
        }
        Ok(ResolverParams {
            name: Some(name.clone()),
            params: Some(Json(resolver.params.clone())),
            result: resolver.result.clone(),
            basic_result_query: Some(resolver.basic_result_query.clone()),
        })
    }
}

/// What `params` answers.
#[derive(SimpleObject, Debug)]
#[graphql(name = "ResolverParams")]
pub struct ResolverParams {
    name: Option<String>,
    params: Option<Json<Value>>,
    result: Option<String>,
    basic_result_query: Option<String>,
}

/// The `params` query. Merge it into the schema's query:
///
/// ```
/// use async_graphql::{EmptyMutation, EmptySubscription, MergedObject, Object, Schema};
/// use orionrs_graphql::{Params, ParamsQuery, ResolverInfo};
///
/// #[derive(Default)]
/// struct LinksQuery;
///
/// #[Object]
/// impl LinksQuery {
///     async fn link_count(&self) -> i32 {
///         0
///     }
/// }
///
/// #[derive(MergedObject, Default)]
/// struct Query(LinksQuery, ParamsQuery);
///
/// let params = Params::new().resolver(ResolverInfo::query("linkCount", serde_json::json!({})));
/// let schema = Schema::build(Query::default(), EmptyMutation, EmptySubscription).data(params).finish();
/// ```
#[derive(Debug, Default, Clone, Copy)]
pub struct ParamsQuery;

#[Object]
impl ParamsQuery {
    #[allow(clippy::unused_async, reason = "async-graphql resolvers must be async")]
    async fn params(&self, context: &Context<'_>, name: Option<ID>, mutation: Option<bool>) -> Result<Option<ResolverParams>, Error> {
        match context.data_opt::<Params>() {
            Some(params) => params.describe(name, mutation).map(Some),
            None => Params::new().describe(name, mutation).map(Some),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Params, ResolverInfo};

    #[test]
    fn reads_resolvers_from_the_json_of_js() {
        let input_json = r#"[
            {"name": "rename", "mutation": true, "result": "Link", "basicResultQuery": "{ _id }", "params": {"name": {"type": "string"}}},
            {"name": "linkCount", "mutation": false, "result": null, "basicResultQuery": "", "params": {}}
        ]"#;

        let actual = Params::new().with_json(input_json).unwrap();

        let rename = ResolverInfo::mutation("rename", json!({"name": {"type": "string"}})).returns("Link", "{ _id }");
        let expected = Params::new().resolver(rename).resolver(ResolverInfo::query("linkCount", json!({})));
        assert_eq!(actual.resolvers, expected.resolvers);
        assert!(Params::new().with_json("{}").is_err());
    }

    #[test]
    fn serializes_resolver_info_like_params_answers() {
        let input = ResolverInfo::mutation("rename", json!({})).returns("Link", "{ _id }");

        let actual = serde_json::to_value(&input).unwrap();

        let expected = json!({"name": "rename", "mutation": true, "params": {}, "result": "Link", "basicResultQuery": "{ _id }"});
        assert_eq!(actual, expected);
        assert_eq!(serde_json::from_value::<ResolverInfo>(actual).unwrap(), input);
    }
}
