# orionrs-mongo

Use the Rust MongoDB driver with existing Orionjs data. Set `MONGO_URL` or the `mongo_url` file key to a connection string that includes the database name.

Use `Id<T>` for typed string IDs. Match existing field names with Serde and check how dates and IDs appear in BSON before migrating a collection. The crate provides helpers for Orionjs indexes, generated IDs and removing undefined properties from raw JavaScript input.

Import `MongoResultExt` and call `.mongo()?` on a driver result to convert failures into Orion errors. A duplicate key becomes a `notUnique` validation error. Apply any schema validation or application hooks in your own write path.

[Store and retrieve an item](https://orionrs.dev/data/mongodb) · [Configuration](https://orionrs.dev/data/env)
