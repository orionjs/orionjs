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
///
/// #[derive(Clone, PartialEq, Message)]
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
///         fn get_name(GetName) -> String = "getName";
///         event NameChanged = "catalog.nameChanged";
///     }
/// }
///
/// # async fn example() -> orionrs_core::Result<()> {
/// let echoes = Echoes::new().service(CatalogClient::SERVICE, "http://localhost:3000/echoes-services");
/// let catalog = CatalogClient::new(echoes.requester());
/// let name = catalog.get_name(GetName { id: "a1".into() }).await?;
/// # Ok(()) }
/// ```
///
/// Unmarked methods use binary Protobuf and need only `prost::Message` types. Register
/// [`Echoes::request`](crate::Echoes::request) on the server. For a method that supports
/// both formats, add `, dual` after the wire name and register
/// [`Echoes::dual_request`](crate::Echoes::dual_request). Dual methods need both Protobuf
/// and Serde. They start with Protobuf. Call `with_json()` to reach older servers or
/// `with_protobuf()` to restore the default. Mark Serde-only methods `, json` to always
/// send JSON and register [`Echoes::json_request`](crate::Echoes::json_request).
/// Publish events separately with [`crate::Publisher::publish`].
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

            /// Use this requester's settings and send Protobuf unless a method specifies JSON.
            $vis fn new(requester: $crate::Requester) -> Self {
                Self { requester, protobuf: true }
            }

            /// Use JSON for dual methods. Single-format methods keep their declared encoding.
            #[must_use]
            $vis fn with_json(mut self) -> Self {
                self.protobuf = false;
                self
            }

            /// Restore Protobuf for dual methods. JSON-only methods keep using JSON.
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
            $client.requester.send(&$params).await
        } else {
            $client.requester.send_json(&$params).await
        }
    };
    (@send $client:ident, $params:ident, json) => {
        $client.requester.send_json(&$params).await
    };
    (@send $client:ident, $params:ident) => {
        $client.requester.send(&$params).await
    };
    (@send $client:ident, $params:ident, $other:ident) => {
        compile_error!("expected 'dual' or 'json' after the method name, or omit the mode for Protobuf")
    };
}
