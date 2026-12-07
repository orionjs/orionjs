# orionrs-schema

Orionjs schemas in Rust. Cleans and validates values exactly like `@orion-js/schema` (the `cleanAndValidate` that resolvers, echoes and models run on their params), so a Rust service that replaces an Orionjs one accepts, converts and rejects the same input, with the same error keys, codes and order.

```rust
use orionrs_schema::{Field, FieldType, Schema};

let address = Schema::new().field("street", Field::string()).field("number", Field::integer().optional());
let params = Schema::new()
    .field("name", Field::string().label("Name").min(3))
    .field("email", Field::email())
    .field("tags", Field::array(FieldType::String).default_value(Vec::<String>::new()))
    .field("address", Field::schema(address).optional());

// Cleans, validates and deserializes. `{"address": {}}` fails like in JS:
// `Validation Error: {name: required, email: required, address.street: required}`.
let input: CreateUser = params.parse(json).await?;
```

Values are `bson::Bson`: dates stay dates, and numbers are stored like the Node MongoDB driver stores JS numbers (int32 when it is an integer that fits, double otherwise). A missing key is `undefined`, `Bson::Null` is `null`.

`orionrs` re-exports it as `orionrs::schema`. See the [Orion v5 guide](https://www.orionjs.com/guides/v5).
