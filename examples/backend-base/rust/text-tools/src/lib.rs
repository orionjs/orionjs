use orion_native::prelude::*;

/// In TypeScript: `slugify(names: string[]): Promise<string[]>`.
#[export]
pub fn slugify(names: Vec<String>) -> Result<Vec<String>> {
  if names.iter().any(|name| name.trim().is_empty()) {
    return Err(NativeError::validation([("names", "notEmpty")]));
  }
  Ok(names.iter().map(|name| to_slug(name)).collect())
}

fn to_slug(name: &str) -> String {
  let lowered = name.trim().to_lowercase();
  let mapped: String = lowered.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
  mapped.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-")
}
