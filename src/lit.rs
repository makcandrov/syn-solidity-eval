use crate::error::EvalErrorKind;
use alloy_primitives::{U256, hex};
use syn_solidity::{LitHexStr, LitNumber};

pub(crate) fn number<E>(lit: &LitNumber, denom: u64) -> Result<U256, EvalErrorKind<E>> {
    let invalid = |msg: &str| EvalErrorKind::InvalidLiteral(format!("`{}` {msg}", lit.token()));
    if !lit.suffix().is_empty() {
        return Err(invalid("has an unexpected suffix"));
    }
    let overflow = || invalid("does not fit in 256 bits");

    let digits = lit.base10_digits();
    let (mantissa, exp) = match digits.split_once(['e', 'E']) {
        Some((mantissa, exp)) => (
            mantissa,
            exp.parse::<i64>()
                .map_err(|_| invalid("has an invalid exponent"))?,
        ),
        None => (digits, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let value = match [int, frac].concat() {
        digits if digits.is_empty() => U256::ZERO,
        digits => U256::from_str_radix(&digits, 10).map_err(|_| overflow())?,
    };
    let value = value.checked_mul(U256::from(denom)).ok_or_else(overflow)?;
    if value.is_zero() {
        return Ok(value);
    }

    let exp = exp.saturating_sub(frac.len() as i64);
    let scale = U256::from(10).checked_pow(U256::from(exp.unsigned_abs()));
    if exp >= 0 {
        scale
            .and_then(|scale| value.checked_mul(scale))
            .ok_or_else(overflow)
    } else {
        match scale {
            Some(scale) if (value % scale).is_zero() => Ok(value / scale),
            _ => Err(invalid("is not an integer")),
        }
    }
}

pub(crate) fn hex_str<E>(lit: &LitHexStr) -> Result<Vec<u8>, EvalErrorKind<E>> {
    let mut out = Vec::new();
    for part in &lit.values {
        let value = part.value();
        let digits: String = value.chars().filter(|&c| c != '_').collect();
        let bytes = hex::decode(digits)
            .map_err(|_| EvalErrorKind::InvalidLiteral(format!("invalid hex string `{value}`")))?;
        out.extend(bytes);
    }
    Ok(out)
}
