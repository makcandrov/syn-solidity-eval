# syn-solidity-eval

Evaluate `syn-solidity` expressions.

```rust
use alloy_primitives::{U256, keccak256};
use syn::parse_str;
use syn_solidity::Expr;
use syn_solidity_eval::eval;

let expr = parse_str::<Expr>("2 ** 2 + 2 * 3 / 2 - 1").unwrap();
let expected = U256::from(2usize.pow(2) + 2 * 3 / 2 - 1);
assert_eq!(eval(&expr).unwrap(), expected);

let expr = parse_str::<Expr>(r#"uint(keccak256("hello")) - 0xAA"#).unwrap();
let expected = U256::from_be_bytes(keccak256(b"hello").0) - U256::from(0xAA);
assert_eq!(eval(&expr).unwrap(), expected);
```
