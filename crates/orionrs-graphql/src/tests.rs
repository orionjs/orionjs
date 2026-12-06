#![allow(clippy::unused_async, reason = "async-graphql resolvers must be async")]

use async_graphql::{Context, EmptySubscription, MergedObject, Object, Schema};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::response::Response;
use axum::routing::get;
use http_body_util::BodyExt;
use orionrs_core::Error;
use orionrs_mongo::bson::DateTime;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{Date, GraphQLRequest, Params, ParamsQuery, ResolverInfo, execute};

#[derive(Default)]
struct ExamplesQuery;

#[Object]
impl ExamplesQuery {
    async fn hello(&self, name: Option<String>) -> String {
        format!("Hello {}", name.unwrap_or_default())
    }

    async fn count(&self, value: i32) -> i32 {
        value
    }

    async fn viewer(&self, context: &Context<'_>) -> Option<String> {
        context.data_opt::<String>().cloned()
    }

    async fn not_found(&self) -> Result<Option<String>, Error> {
        Err(Error::user_with_extra("notFound", "Example not found", json!({"id": 1})))
    }

    async fn broken(&self) -> Result<Option<String>, Error> {
        Err(Error::internal("password=hunter2"))
    }

    async fn io(&self) -> async_graphql::Result<Option<String>> {
        Err(std::io::Error::other("disk is full"))?
    }

    async fn date(&self, date: Date) -> Date {
        date
    }

    async fn forbidden(&self) -> Result<Option<String>, Error> {
        Err(Error::permissions("read"))
    }

    async fn labeled(&self) -> Result<Option<String>, Error> {
        Err(Error::validation_with_labels([("url", "required")], [("url", "URL a donde apunta")]))
    }

    async fn leaky(&self) -> Result<Option<String>, Error> {
        Err(Error::internal("Failed to parse mongodb://admin:hunter2@db"))
    }

    async fn required(&self) -> Result<String, Error> {
        Err(Error::user("notFound", "Not found"))
    }

    async fn example(&self) -> Example {
        Example
    }

    async fn examples(&self) -> Option<Vec<Option<Example>>> {
        Some(vec![Some(Example), Some(Example)])
    }

    async fn maybe(&self) -> Option<Example> {
        Some(Example)
    }

    async fn matrix(&self) -> Vec<Vec<Option<Example>>> {
        vec![vec![Some(Example), Some(Example)]]
    }

    async fn sum(&self, input: SumInput) -> i32 {
        input.values.iter().sum()
    }

    async fn epoch(&self) -> Date {
        Date(DateTime::from_millis(0))
    }
}

struct Example;

#[Object]
impl Example {
    async fn name(&self) -> &str {
        "example"
    }

    async fn id(&self) -> Result<String, Error> {
        Err(Error::user("notFound", "Not found"))
    }

    async fn label(&self) -> Result<Option<String>, Error> {
        Err(Error::user("notFound", "Not found"))
    }
}

#[derive(async_graphql::InputObject)]
struct SumInput {
    values: Vec<i32>,
}

#[derive(MergedObject, Default)]
struct Query(ExamplesQuery, ParamsQuery);

static WRITES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct Mutation;

#[Object]
impl Mutation {
    async fn fail(&self) -> Result<i32, Error> {
        Err(Error::user("failed", "Failed"))
    }

    async fn write(&self, value: Option<i32>) -> Option<i32> {
        WRITES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        value
    }

    async fn rename(&self, name: String) -> Result<Option<String>, Error> {
        if name.is_empty() {
            return Err(Error::validation([("name", "required")]));
        }
        Ok(Some(name))
    }
}

type TestSchema = Schema<Query, Mutation, EmptySubscription>;

async fn graphql(axum::extract::State(schema): axum::extract::State<TestSchema>, request: GraphQLRequest) -> Response {
    execute(&schema, request.data("user-1".to_string())).await
}

fn router() -> Router {
    let params = Params::new().resolver(
        ResolverInfo::mutation("rename", json!({"name": {"type": "string", "__graphQLType": "String"}}))
            .returns("Example", "{ _id name }"),
    );
    let schema = crate::schema(Query::default(), Mutation, EmptySubscription).data(params).finish();
    Router::new().route("/graphql", get(graphql).post(graphql)).with_state(schema)
}

async fn send(request: Request<Body>) -> (StatusCode, Value) {
    let response = router().oneshot(request).await.unwrap();
    let status = response.status();
    assert_eq!(response.headers()["content-type"], "application/json; charset=utf-8");
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
}

async fn post(body: Value) -> (StatusCode, Value) {
    let request = Request::post("/graphql").header("content-type", "application/json").body(Body::from(body.to_string()));
    send(request.unwrap()).await
}

async fn query(query: &str) -> (StatusCode, Value) {
    post(json!({"query": query})).await
}

#[tokio::test]
async fn runs_operations_with_request_data() {
    let (status, body) = query("{ hello(name: \"Ada\") viewer }").await;
    assert_eq!((status, body), (StatusCode::OK, json!({"data": {"hello": "Hello Ada", "viewer": "user-1"}})));
}

#[tokio::test]
async fn answers_orionjs_errors_with_their_extensions() {
    let (status, body) = query("{ hello notFound }").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"], json!({"hello": "Hello ", "notFound": null}));
    let error = &body["errors"][0];
    assert_eq!(error["message"], "Example not found");
    assert_eq!(error["path"], json!(["notFound"]));
    assert_eq!(
        error["extensions"],
        json!({
            "isOrionError": true,
            "isValidationError": false,
            "code": "notFound",
            "hash": "165047b5b5",
            "info": {"error": "notFound", "message": "Example not found", "extra": {"id": 1}},
        })
    );

    let (_, body) = post(json!({"query": "mutation { rename(name: \"\") }"})).await;
    assert_eq!(body["data"], json!({"rename": null}));
    let error = &body["errors"][0];
    assert_eq!(error["message"], "Validation Error: {name: required}");
    assert_eq!(error["extensions"]["isValidationError"], true);
    assert_eq!(error["extensions"]["code"], "validationError");
    assert_eq!(error["extensions"]["info"]["validationErrors"], json!({"name": "required"}));
}

#[tokio::test]
async fn hides_internal_errors() {
    for field in ["broken", "io"] {
        let (_, body) = query(&format!("{{ {field} }}")).await;
        let error = &body["errors"][0];
        assert_eq!(error["message"], "Internal server error");
        assert_eq!(error["extensions"]["code"], "INTERNAL_SERVER_ERROR");
        assert_eq!(error["extensions"]["isOrionError"], false);
        assert_eq!(error["extensions"]["hash"].as_str().unwrap().len(), 10);
        assert!(!body.to_string().contains("hunter2") && !body.to_string().contains("disk"));
    }
}

#[tokio::test]
async fn answers_operations_that_dont_run_like_apollo() {
    let (status, body) = query("{ hello(").await;
    assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::BAD_REQUEST, &json!("GRAPHQL_PARSE_FAILED")));

    let (status, body) = query("{ missing }").await;
    assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::BAD_REQUEST, &json!("GRAPHQL_VALIDATION_FAILED")));
    assert!(body.get("data").is_none() && body["errors"][0].get("path").is_none());

    let (status, body) = query("{ count(value: \"x\") }").await;
    assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::BAD_REQUEST, &json!("GRAPHQL_VALIDATION_FAILED")));

    let variables = |value: Value| json!({"query": "query($value: Int!) { count(value: $value) }", "variables": {"value": value}});
    for value in [json!("x"), json!(9_999_999_999_i64)] {
        let (status, body) = post(variables(value)).await;
        assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::OK, &json!("BAD_USER_INPUT")));
    }
    let (status, body) = post(json!({"query": "query($value: Int!) { count(value: $value) }"})).await;
    assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::OK, &json!("BAD_USER_INPUT")));

    let (status, body) = query("query A { hello } query B { hello }").await;
    assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::BAD_REQUEST, &json!("OPERATION_RESOLUTION_FAILURE")));
}

#[tokio::test]
async fn refuses_requests_apollo_refuses() {
    let bad_request = |message: &str| json!({"errors": [{"message": message, "extensions": {"code": "BAD_REQUEST"}}]});

    let request = Request::post("/graphql").header("content-type", "text/plain").body(Body::from("{}")).unwrap();
    let (status, body) = send(request).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["errors"][0]["message"].as_str().unwrap().contains("Cross-Site Request Forgery"));

    let (status, body) = post(json!([{"query": "{ hello }"}])).await;
    assert_eq!((status, body), (StatusCode::BAD_REQUEST, bad_request("Operation batching disabled.")));

    let (status, body) = post(json!({"variables": {}})).await;
    let message = "GraphQL operations must contain a non-empty `query` or a `persistedQuery` extension.";
    assert_eq!((status, body), (StatusCode::BAD_REQUEST, bad_request(message)));

    let request = Request::post("/graphql").header("content-type", "application/json").body(Body::from("{")).unwrap();
    assert_eq!(send(request).await, (StatusCode::BAD_REQUEST, bad_request("POST body sent invalid JSON.")));
}

#[tokio::test]
async fn runs_queries_sent_with_get() {
    let get = |uri: &str, preflight: bool| {
        let mut request = Request::get(uri);
        if preflight {
            request = request.header("apollo-require-preflight", "true");
        }
        request.body(Body::empty()).unwrap()
    };
    let (status, body) = send(get("/graphql?query=%7B%20hello%20%7D", true)).await;
    assert_eq!((status, body), (StatusCode::OK, json!({"data": {"hello": "Hello "}})));

    let (status, _) = send(get("/graphql?query=%7B%20hello%20%7D", false)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, body) = send(get("/graphql?query=mutation%20%7B%20rename(name%3A%20%22a%22)%20%7D", true)).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body["errors"][0]["message"], "Can only perform a mutation operation from a POST request.");
}

#[tokio::test]
async fn describes_resolvers_for_autoform() {
    let (_, body) = query("{ params(name: \"rename\", mutation: true) { name params result basicResultQuery } }").await;
    assert_eq!(
        body,
        json!({"data": {"params": {
            "name": "rename",
            "params": {"name": {"type": "string", "__graphQLType": "String"}},
            "result": "Example",
            "basicResultQuery": "{ _id name }",
        }}})
    );

    let (_, body) = query("{ params(name: \"rename\", mutation: false) { name } }").await;
    assert_eq!(body["errors"][0]["message"], "\"rename\" is  a mutation");
    let (_, body) = query("{ params(name: \"other\", mutation: true) { name } }").await;
    assert_eq!(body["errors"][0]["extensions"]["code"], "notFound");
    assert_eq!(body["errors"][0]["message"], "Mutation named \"other\" not found");
    let (_, body) = query("{ params { name } }").await;
    assert_eq!(body["errors"][0]["message"], "Validation Error: {name: required, mutation: required}");
    let (_, body) = query("{ params(name: \"params\", mutation: false) { result } }").await;
    assert_eq!(body["data"]["params"]["result"], "ResolverParams");
}

#[tokio::test]
async fn reads_and_writes_dates_like_orionjs() {
    let (_, body) = query("{ date(date: \"2026-01-02T03:04:05.006Z\") epoch }").await;
    assert_eq!(body["data"], json!({"date": "2026-01-02T03:04:05.006Z", "epoch": "1970-01-01T00:00:00.000Z"}));
    let (status, body) = query("{ date(date: \"yesterday\") }").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["errors"][0]["message"].as_str().unwrap().contains("invalid date-time-string yesterday"));
}

#[tokio::test]
async fn keeps_resolver_errors_out_of_request_errors() {
    let (status, body) = query("{ hello leaky }").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"], json!({"hello": "Hello ", "leaky": null}));
    assert_eq!(body["errors"][0]["message"], "Internal server error");
    assert!(!body.to_string().contains("hunter2"));
}

#[tokio::test]
async fn sets_null_on_the_closest_nullable_field() {
    let (_, body) = query("{ hello required }").await;
    assert_eq!(body["data"], Value::Null);
    let (_, body) = query("{ hello example { name label } }").await;
    assert_eq!(body["data"], json!({"hello": "Hello ", "example": {"name": "example", "label": null}}));
    let (_, body) = query("{ hello item: example { name id } }").await;
    assert_eq!(body["data"], Value::Null);
    let (_, body) = query("{ hello example { label } }").await;
    assert_eq!(body["data"], json!({"hello": "Hello ", "example": {"label": null}}));
    let (_, body) = query("{ examples { name id } }").await;
    assert_eq!(body["data"], json!({"examples": [null, null]}));
    let (_, body) = query("{ examples { ... on Example { label } } }").await;
    assert_eq!(body["data"], json!({"examples": [{"label": null}, {"label": null}]}));
    assert_eq!(body["errors"][1]["path"], json!(["examples", 1, "label"]));

    // Fields selected twice are merged; a null of one selection wins, in any order.
    for query_text in ["{ maybe { name } maybe { id } }", "{ maybe { id } maybe { name } }"] {
        let (_, body) = query(query_text).await;
        assert_eq!(body["data"], json!({"maybe": null}));
    }
    let (_, body) = query("{ examples { name } examples { id } }").await;
    assert_eq!(body["data"], json!({"examples": [null, null]}));
    let (_, body) = query("{ matrix { id } }").await;
    assert_eq!(body["data"], json!({"matrix": [[null, null]]}));
}

#[tokio::test]
async fn checks_variables_before_running_mutations() {
    let before = WRITES.load(std::sync::atomic::Ordering::SeqCst);
    let mutation = "mutation($name: String!) { write(value: 1) rename(name: $name) }";
    let (status, body) = post(json!({"query": mutation})).await;
    assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::OK, &json!("BAD_USER_INPUT")));
    assert_eq!(body["errors"][0]["message"], "Variable \"$name\" of required type \"String!\" was not provided.");
    assert_eq!(WRITES.load(std::sync::atomic::Ordering::SeqCst), before);

    let defaulted = json!({"query": "mutation($name: String! = \"a\") { write(value: 1) rename(name: $name) }", "variables": {"name": null}});
    let (status, body) = post(defaulted).await;
    assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::OK, &json!("BAD_USER_INPUT")));
    assert_eq!(WRITES.load(std::sync::atomic::Ordering::SeqCst), before);

    let nested = json!({"query": "query($value: Int!) { sum(input: {values: [$value]}) }", "variables": {"value": "x"}});
    let (status, body) = post(nested).await;
    assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::OK, &json!("BAD_USER_INPUT")));

    let sibling = json!({"query": "query($value: Int!) { sum(input: {values: [$value, \"x\"]}) }", "variables": {"value": 1}});
    let (status, body) = post(sibling).await;
    assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::BAD_REQUEST, &json!("GRAPHQL_VALIDATION_FAILED")));

    let before = WRITES.load(std::sync::atomic::Ordering::SeqCst);
    let (_, body) = post(json!({"query": "mutation { fail write(value: 1) }"})).await;
    assert_eq!(body["data"], Value::Null);
    assert_eq!(WRITES.load(std::sync::atomic::Ordering::SeqCst), before, "a mutation stops at a failed non-null field");

    // Queries run every root field: both errors are reported.
    let (_, body) = query("{ required notFound }").await;
    assert_eq!((&body["data"], body["errors"].as_array().unwrap().len()), (&Value::Null, 2));

    let both = json!({"query": "query($value: Int!) { count(value: $value) missing }", "variables": {"value": "x"}});
    let (status, body) = post(both).await;
    assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::BAD_REQUEST, &json!("GRAPHQL_VALIDATION_FAILED")));
    assert_eq!(body["errors"].as_array().unwrap().len(), 1, "{body}");

    let invalid = json!({"query": "query($value: Int!) { missing }"});
    let (status, body) = post(invalid).await;
    assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::BAD_REQUEST, &json!("GRAPHQL_VALIDATION_FAILED")));
}

#[tokio::test]
async fn refuses_what_apollo_refuses_over_get() {
    let get = |method: &str, uri: &str| {
        Request::builder().method(method).uri(uri).header("apollo-require-preflight", "true").body(Body::empty()).unwrap()
    };
    let (status, _) = send(get("GET", "/graphql?query=mutation%20Named%20%7B%20write%20%7D")).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let (status, body) = send(get("GET", "/graphql?query=%7B%20hello%20%7D&query=%7B%20count%20%7D")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["errors"][0]["message"], "The 'query' search parameter may only be specified once.");
    let response = router().oneshot(get("HEAD", "/graphql?query=%7B%20hello%20%7D")).await.unwrap();
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);

    let (status, body) = send(get("GET", "/graphql?query=mutation%20%7B%20write%20%7D&operationName=Other")).await;
    assert_eq!((status, &body["errors"][0]["extensions"]["code"]), (StatusCode::BAD_REQUEST, &json!("OPERATION_RESOLUTION_FAILURE")));
}

#[tokio::test]
async fn describes_invalid_variables_like_graphql_js() {
    let request = json!({"query": "query($date: Date!) { date(date: $date) }", "variables": {"date": "x"}});
    let (status, body) = post(request).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["errors"][0],
        json!({
            "message": "Variable \"$date\" got invalid value \"x\"; DateTime cannot represent an invalid date-time-string x.",
            "locations": [{"line": 1, "column": 7}],
            "extensions": {"code": "BAD_USER_INPUT"},
        })
    );
}

#[tokio::test]
async fn answers_permissions_errors_and_labels_like_orionjs() {
    let (_, body) = query("{ forbidden labeled }").await;
    assert_eq!(body["errors"][0]["message"], "Client is not allowed to perform this action [read]");
    assert_eq!(
        body["errors"][0]["extensions"]["info"],
        json!({"error": "PermissionsError", "message": "Client is not allowed to perform this action [read]", "type": "read"})
    );
    assert_eq!(body["errors"][0]["extensions"]["code"], "PermissionsError");
    assert_eq!(body["errors"][1]["extensions"]["info"]["labels"], json!({"url": "URL a donde apunta"}));
}

#[tokio::test]
async fn rounds_dates_down_like_javascript() {
    let (_, body) = query("{ date(date: \"1969-12-31T23:59:59.9995Z\") }").await;
    assert_eq!(body["data"]["date"], "1969-12-31T23:59:59.999Z");
}
