# orionrs-mongo

The official MongoDB driver, connected the way Orionjs connects (`mongo_url` / `MONGO_URL` from the env file), with the Node driver's pool size, plus Orionjs ids (`typedId` strings, the typed `Id<T>`, `generateId` and ObjectId strings) and the indexes `createCollection` creates on start. `.mongo()` turns driver errors into the errors Orionjs collections throw (a duplicate key is a `notUnique` validation error), and `remove_undefined` leaves out the `undefined` properties of raw JS params before writing them. No schemas or hooks: you use `mongodb` directly.

See the [Orion v5 guide](https://www.orionjs.com/guides/v5).
