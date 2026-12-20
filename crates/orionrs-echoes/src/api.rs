/// Declare the public Echoes contract once, in the service's API crate.
///
/// Each request gets an [`EchoRequest`](crate::EchoRequest) implementation and a client method.
/// Each event gets an [`EchoEvent`](crate::EchoEvent) implementation. Use a distinct input type
/// per operation. Within one invocation, the macro checks for duplicate wire method names
/// and duplicate event topics separately at compile time.
/// Set timeouts and retries on the [`Requester`](crate::Requester). For per-method defaults,
/// leave that request out of the macro and implement `EchoRequest` by hand.
/// Client methods accept the input struct or a value convertible into it. Pass the value
/// directly so Rust can infer its type without an intermediate `.into()`.
///
/// ```no_run
/// use orionrs_echoes::{echo_api, Echoes};
/// use prost::Message;
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
/// pub struct GetName {
///     #[prost(string, tag = "1")]
///     pub id: String,
/// }
///
/// #[derive(Clone, PartialEq, Message)]
/// pub struct NameChanged {
///     #[prost(string, tag = "1")]
///     pub id: String,
/// }
///
/// echo_api! {
///     pub CatalogClient("catalog") {
///         fn get_name(GetName) -> String = "getName", dual;
///         event NameChanged = "catalog.nameChanged";
///     }
/// }
///
/// # async fn example() -> orionrs_core::Result<()> {
/// let echoes = Echoes::new().service(CatalogClient::SERVICE, "http://localhost:3000/echoes-services");
/// let catalog = CatalogClient::new(echoes.requester()).with_protobuf();
/// let name = catalog.get_name(GetName { id: "a1".into() }).await?;
/// # Ok(()) }
/// ```
///
/// For new Rust clients, mark methods `, dual` and call `with_protobuf()`. Register
/// [`Echoes::dual_request`](crate::Echoes::dual_request) on the server to support both formats.
/// Dual methods need Serde and `prost::Message`. Clients without `with_protobuf()` send JSON,
/// as do unmarked methods. Publish events separately with [`crate::Publisher::publish_protobuf`].
#[macro_export]
macro_rules! echo_api {
    (
        $vis:vis $client:ident($service:literal) {
            $(fn $method:ident($input:ty) -> $output:ty = $wire:tt $(, $mode:ident)?;)+
            $(event $event:ty = $topic:tt;)*
        }
    ) => {
        $crate::echo_api!(@distinct $($wire),+);
        $crate::echo_api!(@distinct $($topic),*);

        $(
            impl $crate::EchoRequest for $input {
                const SERVICE: ::core::option::Option<&'static str> = ::core::option::Option::Some($client::SERVICE);
                const METHOD: &'static str = $wire;
                type Response = $output;
            }
        )+
        $(
            impl $crate::EchoEvent for $event {
                const TOPIC: &'static str = $topic;
            }
        )*

        #[derive(Clone, Debug)]
        $vis struct $client {
            requester: $crate::Requester,
            protobuf: bool,
        }

        impl $client {
            /// The key for `Echoes::service` when configuring this client.
            $vis const SERVICE: &'static str = $service;

            /// Use the service URLs, password, retries and timeout of this requester.
            $vis fn new(requester: $crate::Requester) -> Self {
                Self { requester, protobuf: false }
            }

            /// Send Protobuf for operations declared as dual. Other methods keep using JSON.
            #[must_use]
            $vis fn with_protobuf(mut self) -> Self {
                self.protobuf = true;
                self
            }

            $(
                $vis async fn $method(&self, params: impl ::core::convert::Into<$input>) -> $crate::EchoResult<$output> {
                    let params: $input = params.into();
                    $crate::echo_api!(@send self, params $(, $mode)?)
                }
            )+
        }
    };
    // Keep the original tokens (`tt`) so Rust flags duplicate patterns at the call site
    // even when the API lives in another crate. The closure is never called.
    (@distinct) => {};
    (@distinct $($name:tt),+) => {
        #[deny(unreachable_patterns)]
        const _: fn(&str) -> bool = |name| ::core::matches!(name, $($name)|+);
    };
    (@send $client:ident, $params:ident, dual) => {
        if $client.protobuf {
            $client.requester.send_protobuf(&$params).await
        } else {
            $client.requester.send(&$params).await
        }
    };
    (@send $client:ident, $params:ident) => {
        $client.requester.send(&$params).await
    };
    (@send $client:ident, $params:ident, $other:ident) => {
        compile_error!("expected 'dual' after the method name, or omit the mode for JSON")
    };
}
