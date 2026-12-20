use std::sync::Arc;

use buffa::MessageName;
use connectrpc::{ConnectError, ErrorDetail, RequestContext, Response, ServiceRequest, ServiceResult};
use orionrs::prelude::*;

pub mod proto {
    connectrpc::include_generated!();
}

use proto::catalog::v1::{CatalogService, FieldViolation, PreviewItemRequest, PreviewItemResponse};

struct Catalog;

impl CatalogService for Catalog {
    // This handler always returns an owned message. Connect also accepts borrowed views.
    #[allow(refining_impl_trait)]
    async fn preview_item(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, PreviewItemRequest>,
    ) -> ServiceResult<PreviewItemResponse> {
        let name = orionrs::js::trim(request.name);
        let mut check = Validator::new();
        check.string("name", Some(name)).required().max_len(80);
        check.finish().map_err(validation_error)?;
        Response::ok(PreviewItemResponse { name: name.to_owned(), ..Default::default() })
    }
}

fn validation_error(error: Error) -> ConnectError {
    let Error::Validation { errors, .. } = error else {
        return ConnectError::internal("Internal server error");
    };
    let mut result = ConnectError::invalid_argument("Invalid item name");
    for (field, code) in errors {
        let detail = FieldViolation { field, code: code.to_string(), ..Default::default() };
        result = result.with_detail(ErrorDetail::from_message(FieldViolation::FULL_NAME, &detail));
    }
    result
}

fn routes() -> Router {
    let rpc = connectrpc::Router::new().add_service(Arc::new(Catalog));
    rpc.into_axum_router().route("/health", get(|| async { "ok" }))
}

#[tokio::main]
async fn main() -> Result<(), orionrs::StartError> {
    App::new().routes(routes()).run().await
}
