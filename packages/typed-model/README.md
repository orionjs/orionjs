# @orion-js/typed-model

This package supports existing Orion applications that define models with class decorators. `TypedSchema` and `Prop` are deprecated. Use `@orion-js/schema` for new definitions.

## Define a model with a schema

```typescript
import {schemaWithName, type InferSchemaType} from '@orion-js/schema'

export const UserSchema = schemaWithName('User', {
  firstName: {type: String},
  lastName: {type: String, optional: true},
})

export type User = InferSchemaType<typeof UserSchema>
```

The schema provides runtime field rules and TypeScript infers the optional property. See [validation](https://orionrs.dev/v4/overview/essentials/schema/validation) to check incoming data.

## Maintain a decorated model

The equivalent legacy class uses standard TypeScript decorators. Supply the field type explicitly on each `@Prop`.

```typescript
import {TypedSchema, Prop, getModelForClass} from '@orion-js/typed-model'

@TypedSchema()
class User {
  @Prop({type: String})
  firstName!: string

  @Prop({type: String, optional: true})
  lastName?: string
}

export const UserModel = getModelForClass(User)
```

Call `UserModel.getSchema()` to inspect the fields. When migrating, compare the model name, optional values and serialized fields with the new definition. Move calculated fields such as a full name to a [model resolver](https://orionrs.dev/v4/overview/controllers/modelResolvers).
