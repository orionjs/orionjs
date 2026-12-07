//! The `BigInt` scalar of `@orion-js/graphql`, the GraphQL type of `integer` fields.

use async_graphql::{InputValueError, InputValueResult, Scalar, ScalarType, Value};
use orionrs_core::js::{number_to_string, string_to_number};

/// The largest integer a JS number holds exactly, `Number.MAX_SAFE_INTEGER`.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// The `BigInt` scalar of Orionjs schemas, which `integer` fields and params have in GraphQL:
/// an integer from `-(2^53 - 1)` to `2^53 - 1`. Reads numbers, strings and booleans like
/// `Number(value)` in JS, with the errors of Orionjs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct BigInt(pub i64);

impl From<i64> for BigInt {
    fn from(value: i64) -> Self {
        Self(value)
    }
}

impl From<BigInt> for i64 {
    fn from(value: BigInt) -> Self {
        value.0
    }
}

/// For [`orionrs_core::Validator::integer`].
impl orionrs_core::validation::JsNumber for BigInt {
    fn into_f64(self) -> f64 {
        self.0.into_f64()
    }
}

impl orionrs_core::validation::JsNumber for &BigInt {
    fn into_f64(self) -> f64 {
        self.0.into_f64()
    }
}

#[Scalar(name = "BigInt")]
impl ScalarType for BigInt {
    fn parse(value: Value) -> InputValueResult<Self> {
        let (number, text) = match &value {
            Value::String(text) if text.is_empty() => {
                return Err(InputValueError::custom(
                    "BigInt cannot represent non 53-bit signed integer value: (empty string)",
                ));
            }
            Value::String(text) => (string_to_number(text), text.clone()),
            Value::Number(number) => {
                let number = number.as_f64().unwrap_or(f64::NAN);
                (number, number_to_string(number))
            }
            Value::Boolean(value) => (f64::from(u8::from(*value)), value.to_string()),
            other => (f64::NAN, other.to_string()),
        };
        if number.abs() > MAX_SAFE_INTEGER {
            let message = format!("BigInt cannot represent non 53-bit signed integer value: {text}");
            return Err(InputValueError::custom(message));
        }
        if number.is_nan() || number.fract() != 0.0 {
            return Err(InputValueError::custom(format!("BigInt cannot represent non-integer value: {text}")));
        }
        #[expect(clippy::cast_possible_truncation, reason = "an integer within ±(2^53 - 1), so exact in i64")]
        Ok(Self(number as i64))
    }

    fn to_value(&self) -> Value {
        Value::from(self.0)
    }
}

#[cfg(test)]
mod tests {
    use async_graphql::{ScalarType, Value};

    use super::BigInt;

    fn parse(value: Value) -> Result<i64, String> {
        BigInt::parse(value).map(|value| value.0).map_err(|error| error.into_server_error(async_graphql::Pos::default()).message)
    }

    /// `coerceBigInt` of `@orion-js/graphql`.
    #[test]
    fn reads_values_like_orionjs() {
        assert_eq!(parse(Value::from(12)), Ok(12));
        assert_eq!(parse(Value::from(12.0)), Ok(12));
        assert_eq!(parse(Value::from(" 0x10 ")), Ok(16));
        assert_eq!(parse(Value::from("1e3")), Ok(1000));
        assert_eq!(parse(Value::from("  ")), Ok(0));
        assert_eq!(parse(Value::from(true)), Ok(1));
        assert_eq!(parse(Value::from(-9_007_199_254_740_991_i64)), Ok(-9_007_199_254_740_991));
        let message = |text: &str| format!(r#"Failed to parse "BigInt": BigInt cannot represent {text}"#);
        assert_eq!(parse(Value::from(1.5)), Err(message("non-integer value: 1.5")));
        assert_eq!(parse(Value::from("abc")), Err(message("non-integer value: abc")));
        assert_eq!(parse(Value::from("inf")), Err(message("non-integer value: inf")));
        assert_eq!(parse(Value::from("")), Err(message("non 53-bit signed integer value: (empty string)")));
        assert_eq!(parse(Value::from(9_007_199_254_740_992_i64)), Err(message("non 53-bit signed integer value: 9007199254740992")));
        assert_eq!(parse(Value::from("Infinity")), Err(message("non 53-bit signed integer value: Infinity")));
    }
}
