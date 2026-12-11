# orionrs-core

Decode HTTP requests and return errors that Orionjs clients can display. Applications using [orionrs](https://crates.io/crates/orionrs) already have these types through the prelude.

Use `Path` for route parameters, `Query` for flat query strings, `QsQuery` for nested parameters and `Json` for a JSON body. After decoding, use `Validator` to collect errors for multiple fields. Calling `finish()` returns a validation error with the field paths and labels a form needs.

[Request extractors](https://orionrs.dev/http/routes) · [Validation rules](https://orionrs.dev/http/validation) · [HTTP error bodies](https://orionrs.dev/http/errors)
