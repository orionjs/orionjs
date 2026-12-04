use crate::codec::{CallInput, CallOutput};
use crate::Result;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::LazyLock;

/// How a parameter crosses the boundary.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ParamKind {
  /// Packed with the other plain params into one MessagePack array.
  Packed,
  /// A top-level `Vec<T>`, sent as size-bounded frames.
  Framed,
  /// A `RawBsonList<T>`: raw BSON buffers decoded on the pool.
  Raw,
  /// `Bytes`: passed through without encoding.
  Bytes,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReturnKind {
  Single,
  Framed,
  Bytes,
  Void,
}

#[derive(Debug, Serialize)]
pub struct ParamDef {
  pub name: &'static str,
  pub kind: ParamKind,
  /// TypeScript type of the value, or of one element for framed/raw params.
  pub ts: String,
}

#[derive(Debug, Serialize)]
pub struct ReturnDef {
  pub kind: ReturnKind,
  pub ts: String,
}

pub struct ExportDef {
  /// Cargo package that defines the export; each one becomes a TS service.
  pub library: &'static str,
  pub name: &'static str,
  pub js_name: &'static str,
  pub params: fn() -> Vec<ParamDef>,
  pub returns: fn() -> ReturnDef,
  pub handler: fn(CallInput) -> Result<CallOutput>,
}

pub struct ModelDef {
  pub library: &'static str,
  pub name: &'static str,
  pub decl: fn() -> String,
}

inventory::collect!(ExportDef);
inventory::collect!(ModelDef);

/// Keyed by `library/name`, so two libraries can export functions with the same name.
static EXPORTS: LazyLock<HashMap<String, &'static ExportDef>> = LazyLock::new(|| {
  inventory::iter::<ExportDef>
    .into_iter()
    .map(|def| (format!("{}/{}", def.library, def.name), def))
    .collect()
});

pub(crate) fn find_export(key: &str) -> Option<&'static ExportDef> {
  EXPORTS.get(key).copied()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportSchema {
  library: &'static str,
  name: &'static str,
  js_name: &'static str,
  params: Vec<ParamDef>,
  returns: ReturnDef,
}

#[derive(Serialize)]
struct ModelSchema {
  library: &'static str,
  name: &'static str,
  decl: String,
}

#[derive(Serialize)]
struct Schema {
  version: u32,
  models: Vec<ModelSchema>,
  exports: Vec<ExportSchema>,
}

/// Everything the CLI needs to generate the TypeScript bindings.
pub(crate) fn schema_json() -> String {
  let mut models: Vec<ModelSchema> = inventory::iter::<ModelDef>
    .into_iter()
    .map(|def| ModelSchema { library: def.library, name: def.name, decl: (def.decl)() })
    .collect();
  models.sort_by_key(|model| (model.library, model.name));

  let mut exports: Vec<ExportSchema> = inventory::iter::<ExportDef>
    .into_iter()
    .map(|def| ExportSchema {
      library: def.library,
      name: def.name,
      js_name: def.js_name,
      params: (def.params)(),
      returns: (def.returns)(),
    })
    .collect();
  exports.sort_by_key(|export| (export.library, export.name));

  let schema = Schema { version: 2, models, exports };
  serde_json::to_string(&schema).expect("schema is always serializable")
}
