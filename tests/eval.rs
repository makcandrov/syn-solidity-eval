use alloy_primitives::{U256, b256, keccak256};
use syn_solidity::{Expr, SolPath};
use syn_solidity_eval::{
    EvalErrorKind, Evaluator, Resolved, Resolver, ResolverResult, UnknownIdentifier, eval,
    eval_with,
};

fn parse(src: &str) -> Expr {
    syn::parse_str(src).unwrap_or_else(|e| panic!("failed to parse `{src}`: {e}"))
}

fn ev(src: &str) -> U256 {
    eval(&parse(src)).unwrap_or_else(|e| panic!("`{src}`: {e}"))
}

fn ev_err(src: &str) -> EvalErrorKind<UnknownIdentifier> {
    match eval(&parse(src)) {
        Ok(value) => panic!("`{src}` unexpectedly evaluated to {value:#x}"),
        Err(e) => e.into_kind(),
    }
}

fn parse_defs(defs: &[(&str, &str)]) -> Vec<(String, Expr)> {
    defs.iter()
        .map(|(name, src)| (name.to_string(), parse(src)))
        .collect()
}

#[derive(Clone, Copy)]
struct Consts<'a>(&'a [(String, Expr)]);

impl<'a> Resolver<'a> for Consts<'a> {
    type Error = UnknownIdentifier;

    fn resolve(&self, path: &SolPath) -> ResolverResult<'a, Self> {
        let path = path.to_string();
        self.0
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, expr)| Resolved {
                expr,
                resolver: *self,
            })
            .ok_or(UnknownIdentifier)
    }
}

struct Failing;

impl<'e> Resolver<'e> for Failing {
    type Error = &'static str;

    fn resolve(&self, _: &SolPath) -> ResolverResult<'e, Self> {
        Err("boom")
    }
}

#[derive(Clone, Copy)]
struct Scoped<'a> {
    defs: &'a [(String, Expr)],
    scope: Option<&'a str>,
}

impl<'a> Scoped<'a> {
    fn lookup(&self, name: &str) -> Option<&'a (String, Expr)> {
        self.defs.iter().find(|(n, _)| n == name)
    }
}

impl<'a> Resolver<'a> for Scoped<'a> {
    type Error = UnknownIdentifier;

    fn resolve(&self, path: &SolPath) -> ResolverResult<'a, Self> {
        let path = path.to_string();
        let (name, expr) = self
            .scope
            .and_then(|scope| self.lookup(&format!("{scope}.{path}")))
            .or_else(|| self.lookup(&path))
            .ok_or(UnknownIdentifier)?;
        let scope = name.rsplit_once('.').map(|(scope, _)| scope);
        Ok(Resolved {
            expr,
            resolver: Self { scope, ..*self },
        })
    }
}

fn hash(data: impl AsRef<[u8]>) -> U256 {
    keccak256(data).into()
}

fn u(n: u64) -> U256 {
    U256::from(n)
}

fn neg(n: u64) -> U256 {
    U256::from(n).wrapping_neg()
}

#[test]
fn basic_use_cases() {
    assert_eq!(ev("2**255 - 0xAA"), (u(1) << 255) - u(0xAA));
    assert_eq!(ev(r#"keccak256("erc721")"#), hash("erc721"));
    let defs = parse_defs(&[("SOME_CONST_VALUE", "41")]);
    let value = eval_with(&parse("SOME_CONST_VALUE + 1"), Consts(&defs));
    assert_eq!(value.unwrap(), u(42));
}

#[test]
fn precedence() {
    assert_eq!(ev("1 + 2 * 3"), u(7));
    assert_eq!(ev("2 * 3 + 1"), u(7));
    assert_eq!(ev("10 - 2 - 3"), u(5));
    assert_eq!(ev("100 / 10 / 5"), u(2));
    assert_eq!(ev("10 / 3 * 3"), u(9));
    assert_eq!(ev("2 ** 3 ** 2"), u(512));
    assert_eq!(ev("(1 + 2) * 3"), u(9));
    assert_eq!(ev("1 << 2 + 1"), u(8));
    assert_eq!(ev("1 | 2 & 3"), u(3));
    assert_eq!(ev("6 ^ 3 & 1"), u(7));
    assert_eq!(ev("-2 ** 2"), u(4));
    assert_eq!(ev("-1 + 2"), u(1));
    assert_eq!(ev("~uint256(0) >> 255"), u(1));
    assert_eq!(ev("1 + 2 == 3 ? 10 : 20"), u(10));
    assert_eq!(ev("true ? 1 : 0 + 5"), u(1));
    assert_eq!(ev("false ? 1 : 2 + 5"), u(7));
    assert_eq!(ev("1 > 2 ? 1 : 2 > 1 ? 2 : 3"), u(2));
    assert_eq!(ev("1 < 2 == 2 < 3"), u(1));
    assert_eq!(ev("type(uint8).max - 1"), u(254));
    assert_eq!(ev("1 + type(uint16).max / 2"), u(32768));
}

#[test]
fn literals() {
    assert_eq!(ev("0x00ff"), u(255));
    assert_eq!(ev("1_000"), u(1000));
    assert_eq!(ev("1e18"), u(10u64.pow(18)));
    assert_eq!(ev("2.5e3"), u(2500));
    assert_eq!(ev("1 ether"), u(10u64.pow(18)));
    assert_eq!(ev("1.5 ether"), u(15 * 10u64.pow(17)));
    assert_eq!(ev("0.1 gwei"), u(10u64.pow(8)));
    assert_eq!(ev("2 days"), u(2 * 86400));
    assert_eq!(ev("true"), u(1));
    assert_eq!(
        ev("0xffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"),
        U256::MAX
    );
    assert!(matches!(ev_err("1.5"), EvalErrorKind::InvalidLiteral(_)));
    assert!(matches!(ev_err("1e-1"), EvalErrorKind::InvalidLiteral(_)));
    assert!(matches!(ev_err("1e78"), EvalErrorKind::InvalidLiteral(_)));
    assert_eq!(ev("\"abc\""), U256::from_be_slice(b"abc") << (29 * 8));
}

#[test]
fn type_members() {
    assert_eq!(ev("type(uint256).max"), U256::MAX);
    assert_eq!(ev("type(uint256).max == 2**256 - 1"), u(1));
    assert_eq!(ev("type(uint8).max"), u(255));
    assert_eq!(ev("type(uint8).max + 1"), u(0));
    assert_eq!(ev("type(int8).min"), neg(128));
    assert_eq!(ev("type(int8).max"), u(127));
    assert_eq!(ev("type(int256).min"), u(1) << 255);
}

#[test]
fn conversions() {
    assert_eq!(ev("uint8(300)"), u(44));
    assert_eq!(ev("int8(-1)"), U256::MAX);
    assert_eq!(ev("int8(255)"), U256::MAX);
    assert_eq!(ev("uint8(int8(-1))"), u(255));
    assert_eq!(ev("uint256(int256(-1))"), U256::MAX);
    assert_eq!(
        ev(r#"bytes4(keccak256("transfer(address,uint256)"))"#),
        u(0xa9059cbb) << 224
    );
    assert_eq!(ev("uint32(bytes4(0xa9059cbb))"), u(0xa9059cbb));
    assert_eq!(ev("bytes4(uint32(0xa9059cbb))"), u(0xa9059cbb) << 224);
    assert_eq!(ev("bytes2(bytes4(0x12345678))"), u(0x1234) << 240);
    assert_eq!(
        ev(r#"bytes32("abc")"#),
        U256::from_be_slice(b"abc") << (29 * 8)
    );
    assert_eq!(ev("bytes2(hex\"00_ff\")"), u(0x00ff) << 240);
    assert_eq!(ev("payable(address(0x1234))"), u(0x1234));
    assert_eq!(
        ev(r#"address(uint160(uint256(keccak256("x"))))"#),
        hash("x") & (U256::MAX >> 96)
    );
    assert_eq!(
        ev(r#"bytes32(uint256(keccak256("eip1967.proxy.implementation")) - 1)"#),
        U256::from_be_bytes(
            b256!("360894a13ba1a3210667c828492db98dca3e2076cc3735a920a3ca505d382bbc").0
        )
    );
    assert!(matches!(
        ev_err("bytes4(uint256(1))"),
        EvalErrorKind::Type(_)
    ));
    assert!(matches!(ev_err(r#"bytes2("abc")"#), EvalErrorKind::Type(_)));
}

#[test]
fn signed_arithmetic() {
    assert_eq!(ev("-7 / 2"), neg(3));
    assert_eq!(ev("int256(-7) % 3"), neg(1));
    assert_eq!(ev("int256(-8) >> 1"), neg(4));
    assert_eq!(ev("-1 < 0"), u(1));
    assert_eq!(ev("int8(-1) < int8(0)"), u(1));
    assert_eq!(ev("uint256(int256(-1)) < 0"), u(0));
    assert_eq!(ev("int8(127) + int8(1)"), neg(128));
    assert_eq!(ev("type(int256).min / -1"), u(1) << 255);
}

#[test]
fn logic() {
    assert_eq!(ev("1 > 2 || 3 > 2"), u(1));
    assert_eq!(ev("!(1 > 2)"), u(1));
    assert_eq!(ev("!true"), u(0));
    assert_eq!(ev("false && UNKNOWN"), u(0));
    assert_eq!(ev("true || UNKNOWN"), u(1));
    assert_eq!(ev("true ? 1 : UNKNOWN"), u(1));
    assert_eq!(ev("bytes4(0x12345678) == 0x12345678"), u(1));
}

#[test]
fn builtins() {
    assert_eq!(ev("addmod(type(uint256).max, 2, 10)"), u(7));
    assert_eq!(ev("mulmod(type(uint256).max, type(uint256).max, 7)"), {
        let m = U256::MAX % u(7);
        m * m % u(7)
    });
    assert_eq!(
        ev(r#"keccak256(hex"deadbeef")"#),
        hash([0xde, 0xad, 0xbe, 0xef])
    );
    assert_eq!(ev(r#"keccak256(unicode"é")"#), hash("é"));
    assert_eq!(
        ev(r#"keccak256(bytes.concat("a", bytes2(0x6263)))"#),
        hash("abc")
    );
    assert_eq!(
        ev(r#"keccak256(bytes(string.concat("a", "b")))"#),
        hash("ab")
    );
    assert_eq!(ev(r#""abc".length"#), u(3));
    assert_eq!(ev(r#"bytes("hello").length + 1"#), u(6));
    assert_eq!(ev("bytes4(0).length"), u(4));
}

#[test]
fn abi_encoding() {
    assert_eq!(
        ev(r#"keccak256(abi.encodePacked("a", uint8(1), uint16(2), address(0x01), true))"#),
        hash([b"a".as_slice(), &[1], &[0, 2], &[0; 19], &[1], &[1]].concat())
    );

    let mut encoded = Vec::new();
    encoded.extend(u(1).to_be_bytes::<32>());
    encoded.extend(u(0x40).to_be_bytes::<32>());
    encoded.extend(u(1).to_be_bytes::<32>());
    encoded.extend(b"a".iter().copied().chain([0; 31]));
    assert_eq!(ev(r#"keccak256(abi.encode(1, "a"))"#), hash(&encoded));

    let mut call = keccak256("transfer(address,uint256)")[..4].to_vec();
    call.extend(u(0xbeef).to_be_bytes::<32>());
    call.extend(u(5).to_be_bytes::<32>());
    assert_eq!(
        ev(
            r#"keccak256(abi.encodeWithSignature("transfer(address,uint256)", address(0xbeef), 5))"#
        ),
        hash(&call)
    );
    assert_eq!(
        ev("keccak256(abi.encodeWithSelector(0xa9059cbb, address(0xbeef), 5))"),
        hash(&call)
    );

    assert!(matches!(
        ev_err("keccak256(abi.encodePacked(1))"),
        EvalErrorKind::Type(_)
    ));
}

#[test]
fn resolution() {
    let defs = parse_defs(&[
        ("Lib.CONST", "21"),
        ("A", "B * 2"),
        ("B", "Lib.CONST + 1"),
        ("ROLE", r#"keccak256("MINTER_ROLE")"#),
        ("NAME", r#""Token""#),
        ("LOOP", "LOOP + 1"),
    ]);
    let mut evaluator = Evaluator::new(Consts(&defs));
    let mut ev = |src: &str| evaluator.eval(&parse(src)).map_err(|e| e.into_kind());

    assert_eq!(ev("Lib.CONST * 2 + Lib.CONST").unwrap(), u(63));
    assert_eq!(ev("A").unwrap(), u(44));
    assert_eq!(ev("ROLE").unwrap(), hash("MINTER_ROLE"));
    assert_eq!(ev("keccak256(bytes(NAME))").unwrap(), hash("Token"));
    assert_eq!(ev("NAME.length").unwrap(), u(5));
    assert!(matches!(
        ev("LOOP"),
        Err(EvalErrorKind::RecursionLimit { .. })
    ));
    assert!(matches!(
        ev("Lib.OTHER"),
        Err(EvalErrorKind::Resolver { path, error: UnknownIdentifier }) if path == "Lib.OTHER"
    ));

    let err = eval_with(&parse("1 + X"), Failing).unwrap_err();
    assert!(matches!(err.kind(), EvalErrorKind::Resolver { path, error: "boom" } if path == "X"));
    assert_eq!(err.to_string(), "failed to resolve `X`: boom");
}

#[test]
fn scoped_resolution() {
    let defs = parse_defs(&[
        ("X", "1"),
        ("Lib.X", "2"),
        ("Lib.Y", "X * 10"),
        ("Lib.BAD", "X / 0"),
    ]);
    let mut evaluator = Evaluator::new(Scoped {
        defs: &defs,
        scope: None,
    });
    let mut ev = |src: &str| evaluator.eval(&parse(src)).map_err(|e| e.into_kind());

    assert_eq!(ev("Lib.Y + X").unwrap(), u(21));
    assert!(matches!(ev("Lib.BAD"), Err(EvalErrorKind::DivisionByZero)));
    assert_eq!(ev("X").unwrap(), u(1));
}

#[test]
fn errors() {
    let err = eval(&parse("X + 1")).unwrap_err();
    assert!(matches!(err.kind(), EvalErrorKind::Resolver { path, .. } if path == "X"));
    assert_eq!(err.to_string(), "failed to resolve `X`: unknown identifier");
    assert!(matches!(ev_err("1 / 0"), EvalErrorKind::DivisionByZero));
    assert!(matches!(
        ev_err("1 % (2 - 2)"),
        EvalErrorKind::DivisionByZero
    ));
    assert!(matches!(
        ev_err("msg.sender"),
        EvalErrorKind::Unsupported(_)
    ));
    assert!(matches!(
        ev_err("block.timestamp + 1"),
        EvalErrorKind::Unsupported(_)
    ));
    assert!(matches!(ev_err("foo(1)"), EvalErrorKind::Unsupported(_)));
    assert!(matches!(ev_err("x = 1"), EvalErrorKind::Unsupported(_)));
    assert!(matches!(ev_err("x++"), EvalErrorKind::Unsupported(_)));
    assert!(matches!(ev_err("[1, 2]"), EvalErrorKind::Unsupported(_)));
    assert!(matches!(
        ev_err("type(uint256).name"),
        EvalErrorKind::Unsupported(_)
    ));
    assert!(matches!(
        ev_err("abi.decode(x, (uint256))"),
        EvalErrorKind::Unsupported(_)
    ));
    assert!(matches!(ev_err("true + 1"), EvalErrorKind::Type(_)));
    assert!(matches!(ev_err("bytes32(0) + 1"), EvalErrorKind::Type(_)));
    assert!(matches!(ev_err("2 ** -1"), EvalErrorKind::Type(_)));
    assert!(matches!(ev_err(r#"keccak256(1)"#), EvalErrorKind::Type(_)));
    assert!(matches!(
        ev_err(r#"keccak256("a", "b")"#),
        EvalErrorKind::Type(_)
    ));
    assert!(matches!(
        ev_err(r#""this string literal is longer than thirty-two bytes""#),
        EvalErrorKind::Type(_)
    ));
    assert!(matches!(
        Evaluator::new(())
            .with_max_depth(3)
            .eval(&parse("1 + 2 + 3 + 4"))
            .map_err(|e| e.into_kind()),
        Err(EvalErrorKind::RecursionLimit { .. })
    ));
}
