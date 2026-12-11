# @orion-js/vectors

Install `bun add @orion-js/vectors @aws-sdk/client-s3vectors`. The package includes `S3VectorProvider` and exports the `VectorStorageProvider` and `VectorStore` interfaces for custom implementations. Use a development AWS account and a region where S3 Vectors is available. Running the example can create cloud resources and incur charges.

## Match the embedding dimension

This example uses three numbers to illustrate the shape. Use the actual output dimension of your embedding model. Select an existing development vector bucket or choose a valid bucket name you control.

```typescript
import {S3VectorProvider} from '@orion-js/vectors'

const provider = new S3VectorProvider({s3Options: {region: 'us-east-1'}})
const store = provider.createVectorStore({
  storeName: 'catalog-embeddings-dev',
  index: {dimension: 3, distanceMetric: 'cosine'},
})

await store.insertVectors('items', [
  {key: 'a1', vector: [0.1, 0.8, 0.2], metadata: {category: 'paper'}},
])
const result = await store.queryVectors('items', {
  queryVector: [0.1, 0.8, 0.2],
  topK: 5,
  returnMetadata: true,
})
console.log(result.vectors.map(match => match.key))
```

The namespace `items` identifies the index. The provider starts bucket setup in the background and can create a missing index. Provision the bucket ahead of time if the first write must succeed immediately. If the first write fails, check bucket readiness, the configured region and the application's AWS permissions.

## Interpret the results

The wrapper returns keys and metadata. Load current item details from a repository and enforce the viewer's access there. Keep vectors finite and use a nonzero vector for cosine distance. The alternative metric is `euclidean`.

Use `listVectorKeys` to compare indexed keys with your source records. `deleteVectors` removes selected keys. `deleteNamespace` removes the index. When changing models, populate a new namespace and compare results before switching traffic.
