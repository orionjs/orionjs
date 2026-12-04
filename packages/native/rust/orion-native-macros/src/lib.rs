//! `#[model]` and `#[export]` for orion-native.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{
  parse_macro_input, parse_quote, Error, Fields, FnArg, GenericArgument, ItemFn, ItemStruct, Pat,
  PathArguments, ReturnType, Type,
};

fn last_segment(ty: &Type) -> Option<&syn::PathSegment> {
  match ty {
    Type::Path(path) if path.qself.is_none() => path.path.segments.last(),
    _ => None,
  }
}

/// `Vec<T>` with `name = "Vec"` returns `T`.
fn wrapped<'a>(ty: &'a Type, name: &str) -> Option<&'a Type> {
  let segment = last_segment(ty).filter(|segment| segment.ident == name)?;
  let PathArguments::AngleBracketed(args) = &segment.arguments else {
    return None;
  };
  args.args.iter().find_map(|arg| match arg {
    GenericArgument::Type(ty) => Some(ty),
    _ => None,
  })
}

fn is_named(ty: &Type, name: &str) -> bool {
  last_segment(ty).is_some_and(|segment| segment.ident == name)
}

fn is_unit(ty: &Type) -> bool {
  matches!(ty, Type::Tuple(tuple) if tuple.elems.is_empty())
}

/// `created_at` -> `createdAt`. Names starting with `_` (like `_id`) are kept.
fn camel_case(name: &str) -> String {
  let name = name.trim_start_matches("r#");
  if name.starts_with('_') {
    return name.to_string();
  }
  let mut out = String::new();
  let mut upper = false;
  for c in name.chars() {
    if c == '_' {
      upper = true;
      continue;
    }
    if upper {
      out.extend(c.to_uppercase());
      upper = false;
    } else {
      out.push(c);
    }
  }
  out
}

/// Makes a struct cross the boundary: serde (camelCase keys, `_id` kept,
/// `None` omitted) plus a generated TypeScript interface.
#[proc_macro_attribute]
pub fn model(_attr: TokenStream, item: TokenStream) -> TokenStream {
  let input = parse_macro_input!(item as ItemStruct);
  expand_model(input).unwrap_or_else(Error::into_compile_error).into()
}

fn expand_model(mut input: ItemStruct) -> syn::Result<TokenStream2> {
  if !input.generics.params.is_empty() {
    return Err(Error::new(input.generics.span(), "#[model] does not support generics yet"));
  }
  let name = input.ident.clone();
  let name_str = name.to_string();
  let Fields::Named(fields) = &mut input.fields else {
    return Err(Error::new(input.span(), "#[model] needs a struct with named fields"));
  };

  let mut ts_fields = Vec::new();
  for field in fields.named.iter_mut() {
    let ident = field.ident.as_ref().expect("named field");
    let js_name = camel_case(&ident.to_string());
    let optional = wrapped(&field.ty, "Option").cloned();
    field.attrs.push(parse_quote!(#[serde(rename = #js_name)]));
    if optional.is_some() {
      field.attrs.push(parse_quote!(
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
      ));
    }
    let key = if optional.is_some() { format!("{js_name}?") } else { js_name };
    let ty = optional.unwrap_or_else(|| field.ty.clone());
    ts_fields.push(quote! {
      out.push_str(&::std::format!("  {}: {}\n", #key, <#ty as ::orion_native::TsType>::ts()));
    });
  }

  Ok(quote! {
    #[derive(::orion_native::__private::serde::Serialize, ::orion_native::__private::serde::Deserialize)]
    #[serde(crate = "::orion_native::__private::serde")]
    #input

    impl ::orion_native::TsType for #name {
      fn ts() -> ::std::string::String {
        #name_str.to_string()
      }
    }

    const _: () = {
      fn decl() -> ::std::string::String {
        let mut out = ::std::format!("export interface {} {{\n", #name_str);
        #(#ts_fields)*
        out.push('}');
        out
      }
      ::orion_native::__private::inventory::submit! {
        ::orion_native::__private::ModelDef { library: ::std::env!("CARGO_PKG_NAME"), name: #name_str, decl }
      }
    };
  })
}

/// Exposes a function to JS. In TypeScript it always returns a Promise; the
/// body runs on the orion-native thread pool.
#[proc_macro_attribute]
pub fn export(_attr: TokenStream, item: TokenStream) -> TokenStream {
  let func = parse_macro_input!(item as ItemFn);
  expand_export(func).unwrap_or_else(Error::into_compile_error).into()
}

struct Params {
  extract: Vec<TokenStream2>,
  call_args: Vec<TokenStream2>,
  defs: Vec<TokenStream2>,
}

fn expand_params(func: &ItemFn) -> syn::Result<Params> {
  let mut params = Params { extract: Vec::new(), call_args: Vec::new(), defs: Vec::new() };
  let (mut packed_vars, mut packed_types, mut packed_names) = (Vec::new(), Vec::new(), Vec::new());
  let (mut framed, mut raw, mut bytes) = (0usize, 0usize, 0usize);

  for (i, arg) in func.sig.inputs.iter().enumerate() {
    let FnArg::Typed(arg) = arg else {
      return Err(Error::new(arg.span(), "#[export] functions can't take self"));
    };
    let Pat::Ident(pat) = &*arg.pat else {
      return Err(Error::new(arg.pat.span(), "use a plain identifier for #[export] params"));
    };
    let name = camel_case(&pat.ident.to_string());
    let var = format_ident!("__orion_arg_{}", i);
    let ty = &*arg.ty;

    if let Some(elem) = wrapped(ty, "Vec") {
      params.extract.push(quote! { let #var: #ty = input.take_framed(#framed, #name)?; });
      params.defs.push(param_def(&name, quote!(Framed), quote!(<#elem as ::orion_native::TsType>::ts())));
      framed += 1;
    } else if let Some(elem) = wrapped(ty, "RawBsonList") {
      params.extract.push(quote! { let #var: #ty = input.take_raw(#raw, #name)?; });
      params.defs.push(param_def(&name, quote!(Raw), quote!(<#elem as ::orion_native::TsType>::ts())));
      raw += 1;
    } else if is_named(ty, "Bytes") {
      params.extract.push(quote! { let #var: #ty = input.take_bytes(#bytes); });
      params.defs.push(param_def(&name, quote!(Bytes), quote!("Uint8Array".to_string())));
      bytes += 1;
    } else {
      params.defs.push(param_def(&name, quote!(Packed), quote!(<#ty as ::orion_native::TsType>::ts())));
      packed_vars.push(var.clone());
      packed_types.push(ty.clone());
      packed_names.push(name);
    }
    params.call_args.push(quote!(#var));
  }

  if !packed_vars.is_empty() {
    params.extract.insert(
      0,
      quote! {
        let (#(#packed_vars,)*): (#(#packed_types,)*) = input.decode_packed(&[#(#packed_names),*])?;
      },
    );
  }
  Ok(params)
}

fn param_def(name: &str, kind: TokenStream2, ts: TokenStream2) -> TokenStream2 {
  quote! {
    ::orion_native::__private::ParamDef {
      name: #name,
      kind: ::orion_native::__private::ParamKind::#kind,
      ts: #ts,
    }
  }
}

/// Returns (how to encode `value`, the ReturnDef expression).
fn expand_return(func: &ItemFn) -> (bool, TokenStream2, TokenStream2) {
  let output = quote!(::orion_native::__private::CallOutput);
  let kind = |kind: TokenStream2, ts: TokenStream2| {
    quote! {
      ::orion_native::__private::ReturnDef { kind: ::orion_native::__private::ReturnKind::#kind, ts: #ts }
    }
  };
  let void = (quote! { let _ = value; #output::void() }, kind(quote!(Void), quote!("void".to_string())));

  let ReturnType::Type(_, ty) = &func.sig.output else {
    return (false, void.0, void.1);
  };
  let (fallible, ty) = match wrapped(ty, "Result") {
    Some(inner) => (true, inner),
    None => (false, &**ty),
  };
  let (encode, def) = if is_unit(ty) {
    void
  } else if let Some(elem) = wrapped(ty, "Vec") {
    (quote! { #output::framed(&value) }, kind(quote!(Framed), quote!(<#elem as ::orion_native::TsType>::ts())))
  } else if is_named(ty, "Bytes") {
    (quote! { #output::bytes(value) }, kind(quote!(Bytes), quote!("Uint8Array".to_string())))
  } else {
    (quote! { #output::single(&value) }, kind(quote!(Single), quote!(<#ty as ::orion_native::TsType>::ts())))
  };
  (fallible, encode, def)
}

fn expand_export(func: ItemFn) -> syn::Result<TokenStream2> {
  if func.sig.asyncness.is_some() {
    return Err(Error::new(
      func.sig.asyncness.span(),
      "async #[export] functions are not supported yet; a plain fn already runs off the JS thread",
    ));
  }
  if !func.sig.generics.params.is_empty() {
    return Err(Error::new(func.sig.generics.span(), "#[export] functions can't be generic"));
  }

  let fn_name = &func.sig.ident;
  let name = fn_name.to_string();
  let js_name = camel_case(&name);
  let Params { extract, call_args, defs } = expand_params(&func)?;
  let (fallible, encode, return_def) = expand_return(&func);
  let call = quote!(#fn_name(#(#call_args),*));
  let value = if fallible {
    quote! { let value = #call.map_err(::orion_native::NativeError::from)?; }
  } else {
    quote! { let value = #call; }
  };

  Ok(quote! {
    #func

    const _: () = {
      #[allow(unused_mut)]
      fn handler(
        mut input: ::orion_native::__private::CallInput,
      ) -> ::orion_native::Result<::orion_native::__private::CallOutput> {
        #(#extract)*
        #value
        #encode
      }
      fn params() -> ::std::vec::Vec<::orion_native::__private::ParamDef> {
        ::std::vec![#(#defs),*]
      }
      fn returns() -> ::orion_native::__private::ReturnDef {
        #return_def
      }
      ::orion_native::__private::inventory::submit! {
        ::orion_native::__private::ExportDef {
          library: ::std::env!("CARGO_PKG_NAME"),
          name: #name,
          js_name: #js_name,
          params,
          returns,
          handler,
        }
      }
    };
  })
}
