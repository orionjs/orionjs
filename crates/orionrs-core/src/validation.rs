//! Validation that answers like `@orion-js/schema`: the same keys (`address.street`,
//! `items.0.name`), codes, order and labels in the `ValidationError`, without its schemas. The
//! rules are written where the input is read, on the Rust types the request already has.
//!
//! [`Validator`] only checks: cleaning (trimming strings, defaults) happens before, in the input
//! types or the handler, as `@orion-js/schema` cleans before it validates.

use serde_json::Value;

use crate::error::{Error, ValidationCode};
use crate::js::is_js_space;

/// The codes of `@orion-js/schema` (its `Errors`).
pub mod codes {
    pub const NOT_IN_SCHEMA: &str = "notInSchema";
    pub const REQUIRED: &str = "required";
    pub const UNKNOWN_FIELD_TYPE: &str = "unknownFieldType";
    pub const NOT_AN_ARRAY: &str = "notAnArray";
    pub const NOT_AN_OBJECT: &str = "notAnObject";
    pub const NOT_A_STRING: &str = "notAString";
    pub const NOT_A_DATE: &str = "notADate";
    pub const NOT_AN_INTEGER: &str = "notAnInteger";
    pub const NOT_A_NUMBER: &str = "notANumber";
    pub const NOT_AN_ID: &str = "notAnId";
    pub const STRING_TOO_SHORT: &str = "stringTooShort";
    pub const STRING_TOO_LONG: &str = "stringTooLong";
    pub const NUMBER_TOO_SMALL: &str = "numberTooSmall";
    pub const NUMBER_TOO_BIG: &str = "numberTooBig";
    pub const NOT_A_BOOLEAN: &str = "notABoolean";
    pub const NOT_AN_EMAIL: &str = "notAnEmail";
    pub const NOT_UNIQUE: &str = "notUnique";
    pub const NOT_AN_ALLOWED_VALUE: &str = "notAnAllowedValue";
}

/// Collects validation errors in the order they are found, like the JS errors object.
///
/// ```
/// # use orionrs_core::validation::Validator;
/// # fn check(name: Option<&String>, lat: Option<f64>) -> Result<(), orionrs_core::Error> {
/// let mut validator = Validator::new();
/// validator.string("name", name).required().max_len(60);
/// validator.nest("location", Some(&lat), |validator, lat| {
///     validator.number("lat", *lat).required().min(-90).max(90);
/// });
/// validator.label("name", "Nombre");
/// validator.finish()
/// # }
/// ```
///
/// Each key keeps its first error, and [`Validator::nest`] and [`Validator::list`] skip a value
/// whose key already has one, as JS doesn't validate inside a value that failed. The rules of
/// [`Validator::string`], [`Validator::number`] and the others run when the rule is dropped, at
/// the end of its statement, in the order of `@orion-js/schema` whatever the order of the calls.
#[derive(Debug, Default)]
pub struct Validator {
    path: Vec<String>,
    errors: Vec<(String, ValidationCode)>,
    labels: Vec<(String, String)>,
}

impl Validator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `key` under the current [`Validator::nest`] and [`Validator::list`]. An empty key is the
    /// current value itself (an item of a list).
    fn full_key(&self, key: &str) -> String {
        let parts = self.path.iter().map(String::as_str).chain(std::iter::once(key));
        parts.filter(|part| !part.is_empty()).collect::<Vec<_>>().join(".")
    }

    fn add(&mut self, key: String, code: ValidationCode) {
        if !self.errors.iter().any(|(error_key, _)| *error_key == key) {
            self.errors.push((key, code));
        }
    }

    /// Adds an error to `key`, unless it already has one: the error of a custom rule (`notUnique`,
    /// or [`ValidationCode::error`] for a JS validator that returns an `Error`).
    pub fn push(&mut self, key: &str, code: impl Into<ValidationCode>) {
        self.add(self.full_key(key), code.into());
    }

    /// Whether `key` has an error.
    #[must_use]
    pub fn has_error(&self, key: &str) -> bool {
        let key = self.full_key(key);
        self.errors.iter().any(|(error_key, _)| *error_key == key)
    }

    /// `required` when `value` is missing or `null`. Returns whether it's there. For strings, use
    /// [`Validator::string`], which also rejects an empty one.
    pub fn required<T: ?Sized>(&mut self, key: &str, value: Option<&T>) -> bool {
        if value.is_none() {
            self.push(key, codes::REQUIRED);
        }
        value.is_some()
    }

    /// A string: optional unless [`StringRule::required`], which also rejects `""`. Trim it first
    /// to reject blank strings, like `@orion-js/schema` (which trims before it validates).
    pub fn string<S: AsRef<str>>(&mut self, key: &str, value: Option<S>) -> StringRule<'_, S> {
        StringRule { key: self.full_key(key), validator: self, value, required: false, min: None, max: None, allowed: true }
    }

    /// An email (the `email` type): `notAnEmail` when it doesn't look like one. An empty optional
    /// email is valid.
    pub fn email<S: AsRef<str>>(&mut self, key: &str, value: Option<S>) -> EmailRule<'_, S> {
        EmailRule { key: self.full_key(key), validator: self, value, required: false }
    }

    /// A number (`Number`): `notANumber` when it isn't finite.
    pub fn number<N: JsNumber>(&mut self, key: &str, value: Option<N>) -> NumberRule<'_> {
        self.number_rule(key, value, false)
    }

    /// An integer (`integer`): `notAnInteger` when it has decimals or isn't finite.
    pub fn integer<N: JsNumber>(&mut self, key: &str, value: Option<N>) -> NumberRule<'_> {
        self.number_rule(key, value, true)
    }

    fn number_rule<N: JsNumber>(&mut self, key: &str, value: Option<N>, integer: bool) -> NumberRule<'_> {
        let value = value.map(JsNumber::into_f64);
        NumberRule { key: self.full_key(key), validator: self, value, integer, required: false, min: None, max: None }
    }

    /// An object of any shape (a `blackbox` in Orionjs): `notAnObject` when it's another JSON
    /// value. `null` is missing.
    pub fn object(&mut self, key: &str, value: Option<&Value>) -> TypeRule<'_> {
        let value = value.filter(|value| !value.is_null());
        let valid = value.is_none_or(Value::is_object);
        TypeRule { key: self.full_key(key), validator: self, missing: value.is_none(), valid, code: codes::NOT_AN_OBJECT, required: false }
    }

    /// Validates the fields of an object at `key`, when it's there and `key` has no error.
    /// `required` is a separate rule: call [`Validator::required`] before.
    pub fn nest<T: ?Sized>(&mut self, key: &str, value: Option<&T>, validate: impl FnOnce(&mut Self, &T)) {
        let Some(value) = value else { return };
        if self.has_error(key) {
            return;
        }
        self.path.push(key.to_string());
        validate(self, value);
        self.path.pop();
    }

    /// Validates each item of a list at `key` (`items.0`, `items.1`), when it's there and `key`
    /// has no error. Inside, the item itself is the key `""`: `validator.required("", item)`
    /// reports `items.0`.
    /// `items` is anything iterable: a `&Vec`, a slice, or `[&branch]` to check one item at its
    /// own key (`branches.0`).
    pub fn list<I: IntoIterator>(&mut self, key: &str, items: Option<I>, mut validate: impl FnMut(&mut Self, I::Item)) {
        let Some(items) = items else { return };
        if self.has_error(key) {
            return;
        }
        self.path.push(key.to_string());
        for (index, item) in items.into_iter().enumerate() {
            self.path.push(index.to_string());
            validate(self, item);
            self.path.pop();
        }
        self.path.pop();
    }

    /// The label of `key`, which the error sends when `key` has an error (forms show it).
    pub fn label(&mut self, key: &str, label: impl Into<String>) -> &mut Self {
        self.labels.push((self.full_key(key), label.into()));
        self
    }

    /// The errors so far, in order.
    #[must_use]
    pub fn errors(&self) -> &[(String, ValidationCode)] {
        &self.errors
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }

    /// `Err(Error::Validation)` with the errors and their labels, if any.
    pub fn finish(self) -> Result<(), Error> {
        if self.errors.is_empty() {
            return Ok(());
        }
        Err(Error::validation_with_labels(self.errors, self.labels))
    }
}

/// A number type [`Validator::number`] and [`Validator::integer`] take, read as a JS number.
pub trait JsNumber {
    fn into_f64(self) -> f64;
}

macro_rules! js_number {
    ($($type:ty),*) => {$(
        impl JsNumber for $type {
            #[allow(clippy::cast_precision_loss, clippy::cast_lossless, reason = "JS numbers are doubles")]
            fn into_f64(self) -> f64 {
                self as f64
            }
        }
        impl JsNumber for &$type {
            fn into_f64(self) -> f64 {
                (*self).into_f64()
            }
        }
    )*};
}

js_number!(f64, f32, i64, i32, i16, i8, u64, u32, u16, u8, usize, isize);

/// The rules of a string. They run when it's dropped.
#[derive(Debug)]
pub struct StringRule<'a, S: AsRef<str>> {
    validator: &'a mut Validator,
    key: String,
    value: Option<S>,
    required: bool,
    min: Option<usize>,
    max: Option<usize>,
    allowed: bool,
}

impl<S: AsRef<str>> StringRule<'_, S> {
    /// `required` when missing, `null` or `""`.
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// `stringTooShort` under `min` characters (UTF-16 units, like JS `length`).
    pub fn min_len(mut self, min: usize) -> Self {
        self.min = Some(min);
        self
    }

    /// `stringTooLong` over `max` characters (UTF-16 units, like JS `length`).
    pub fn max_len(mut self, max: usize) -> Self {
        self.max = Some(max);
        self
    }

    /// `notAnAllowedValue` when it isn't one of `allowed` (`allowedValues`).
    pub fn one_of<A: AsRef<str>>(mut self, allowed: impl IntoIterator<Item = A>) -> Self {
        if let Some(value) = &self.value {
            self.allowed = allowed.into_iter().any(|allowed| allowed.as_ref() == value.as_ref());
        }
        self
    }

    /// The `string` type of `@orion-js/schema`: lengths, allowed values, then `""`.
    fn code(&self) -> Option<&'static str> {
        let Some(value) = &self.value else { return self.required.then_some(codes::REQUIRED) };
        let value = value.as_ref();
        let length = value.encode_utf16().count();
        if self.min.is_some_and(|min| length < min) {
            return Some(codes::STRING_TOO_SHORT);
        }
        if self.max.is_some_and(|max| length > max) {
            return Some(codes::STRING_TOO_LONG);
        }
        if !self.allowed {
            return Some(codes::NOT_AN_ALLOWED_VALUE);
        }
        (value.is_empty() && self.required).then_some(codes::REQUIRED)
    }
}

impl<S: AsRef<str>> Drop for StringRule<'_, S> {
    fn drop(&mut self) {
        if let Some(code) = self.code() {
            self.validator.add(std::mem::take(&mut self.key), code.into());
        }
    }
}

/// The rules of a value that must have a JS type. They run when it's dropped.
#[derive(Debug)]
pub struct TypeRule<'a> {
    validator: &'a mut Validator,
    key: String,
    missing: bool,
    valid: bool,
    code: &'static str,
    required: bool,
}

impl TypeRule<'_> {
    /// `required` when missing or `null`.
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
}

impl Drop for TypeRule<'_> {
    fn drop(&mut self) {
        let code = if self.missing { self.required.then_some(codes::REQUIRED) } else { (!self.valid).then_some(self.code) };
        if let Some(code) = code {
            self.validator.add(std::mem::take(&mut self.key), code.into());
        }
    }
}

/// The rules of an email. They run when it's dropped.
#[derive(Debug)]
pub struct EmailRule<'a, S: AsRef<str>> {
    validator: &'a mut Validator,
    key: String,
    value: Option<S>,
    required: bool,
}

impl<S: AsRef<str>> EmailRule<'_, S> {
    /// `required` when missing, `null` or `""`.
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    fn code(&self) -> Option<&'static str> {
        let value = self.value.as_ref().map_or("", AsRef::as_ref);
        if value.is_empty() {
            return self.required.then_some(codes::REQUIRED);
        }
        (!is_email(value)).then_some(codes::NOT_AN_EMAIL)
    }
}

impl<S: AsRef<str>> Drop for EmailRule<'_, S> {
    fn drop(&mut self) {
        if let Some(code) = self.code() {
            self.validator.add(std::mem::take(&mut self.key), code.into());
        }
    }
}

/// The rules of a number. They run when it's dropped.
#[derive(Debug)]
pub struct NumberRule<'a> {
    validator: &'a mut Validator,
    key: String,
    value: Option<f64>,
    integer: bool,
    required: bool,
    min: Option<f64>,
    max: Option<f64>,
}

impl NumberRule<'_> {
    /// `required` when missing or `null`.
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// `numberTooSmall` under `min`.
    pub fn min(mut self, min: impl JsNumber) -> Self {
        self.min = Some(min.into_f64());
        self
    }

    /// `numberTooBig` over `max`.
    pub fn max(mut self, max: impl JsNumber) -> Self {
        self.max = Some(max.into_f64());
        self
    }

    /// The `number` and `integer` types of `@orion-js/schema`.
    fn code(&self) -> Option<&'static str> {
        let Some(value) = self.value else { return self.required.then_some(codes::REQUIRED) };
        if self.integer && !(value.is_finite() && value.fract() == 0.0) {
            return Some(codes::NOT_AN_INTEGER);
        }
        if !value.is_finite() {
            return Some(codes::NOT_A_NUMBER);
        }
        if self.min.is_some_and(|min| value < min) {
            return Some(codes::NUMBER_TOO_SMALL);
        }
        self.max.is_some_and(|max| value > max).then_some(codes::NUMBER_TOO_BIG)
    }
}

impl Drop for NumberRule<'_> {
    fn drop(&mut self) {
        if let Some(code) = self.code() {
            self.validator.add(std::mem::take(&mut self.key), code.into());
        }
    }
}

/// The email regex of `@orion-js/schema`:
/// `^(([^<>()[\]\\.,;:\s@"]+(\.[^<>()[\]\\.,;:\s@"]+)*)|(".+"))@((\[\d{1,3}(\.\d{1,3}){3}])|(([a-zA-Z\-0-9]+\.)+[a-zA-Z]{2,}))$`.
/// The domain has no `@`, so the address splits at the last one.
fn is_email(value: &str) -> bool {
    let Some((local, domain)) = value.rsplit_once('@') else { return false };
    is_email_local(local) && is_email_domain(domain)
}

fn is_email_local(local: &str) -> bool {
    let quoted = local.strip_prefix('"').and_then(|rest| rest.strip_suffix('"'));
    if quoted.is_some_and(|inner| !inner.is_empty() && !inner.chars().any(|character| matches!(character, '\n' | '\r' | '\u{2028}' | '\u{2029}'))) {
        return true;
    }
    let is_atom = |character: char| !"<>()[]\\.,;:@\"".contains(character) && !is_js_space(character);
    local.split('.').all(|part| !part.is_empty() && part.chars().all(is_atom))
}

fn is_email_domain(domain: &str) -> bool {
    let address = domain.strip_prefix('[').and_then(|rest| rest.strip_suffix(']'));
    if let Some(address) = address {
        let parts: Vec<&str> = address.split('.').collect();
        return parts.len() == 4 && parts.iter().all(|part| (1..=3).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit()));
    }
    let Some((labels, top)) = domain.rsplit_once('.') else { return false };
    let is_label = |label: &str| !label.is_empty() && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    top.len() >= 2 && top.bytes().all(|byte| byte.is_ascii_alphabetic()) && labels.split('.').all(is_label)
}

#[cfg(test)]
mod tests;
