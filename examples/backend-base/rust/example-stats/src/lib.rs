use orion_native::prelude::*;

#[model]
pub struct Example {
  pub _id: String,
  pub name: String,
  pub created_at: DateTime,
}

#[model]
pub struct ExampleStats {
  pub count: u32,
  pub average_name_length: f64,
  pub longest_name: Option<String>,
  pub newest_at: Option<DateTime>,
}

/// Reads the documents straight from Mongo (raw BSON), so the JS thread never
/// turns them into objects. In TypeScript: `getExampleStats(examples: Uint8Array[]): Promise<ExampleStats>`.
#[export]
pub fn get_example_stats(examples: RawBsonList<Example>) -> ExampleStats {
  let count = examples.len() as u32;
  let total_length: usize = examples.iter().map(|example| example.name.chars().count()).sum();
  ExampleStats {
    count,
    average_name_length: if count == 0 { 0.0 } else { total_length as f64 / count as f64 },
    longest_name: examples.iter().map(|example| &example.name).max_by_key(|name| name.len()).cloned(),
    newest_at: examples.iter().map(|example| example.created_at).max(),
  }
}
